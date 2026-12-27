//! Диаграммы в проекте: сборка деталей по плану и обновление вслед за таблицей.
//!
//! Обновление сравнивает план прежних данных с планом новых и меняет только то, что стало другим. Поэтому
//! цвет, шрифт или сдвиг, поставленные рукой, переживают новую таблицу.
use super::{Compound, EndLengths, Montage, Project, SequenceId};
use crate::model::{
    beside::Beside,
    chart::{
        Chart, ChartKind, ChartRow, ChartSpec, Grown, HOLE, PartContent, PartRole, PlannedPart,
        Slot, chart_rows, plan,
    },
    clip_style::ClipStyle,
    ids::{ClipId, CompoundId, IdAllocator},
    keyframe::{EasingPreset, KeyframeParameter, StyleParameter, TrackEdit},
    knowledge::Knowledge,
    mask::{ContourPoint, MaskVector},
    outside::{OutsideKnob, OutsideWhat, Socket},
    pivot::PivotSpot,
    project::{
        Clip, ClipOpError, ClipSpec, EditOutcome, GapPolicy, LinkPolicy, Track, TrackKind,
        track_cleanup::automatic_name,
    },
    repaint::Shade,
    ruler,
    settings::FrameSize,
    shape::{PenPath, Shape, ShapeKind, ShapeKnob},
    text::{
        Overflow, TextAlignment, TextCounter, TextEdit, TextParameter, TextPresentation, can_count,
    },
    time::{TICKS_PER_SECOND, Time, TimeRange},
};
use property::{Id, KnobValue};
use std::collections::BTreeMap;

const TEXT_WEIGHT: u16 = 500;
const VALUE_WEIGHT: u16 = 700;
/// Мельче половины буквы не ужимаются: дальше их не прочесть.
const SMALLEST_TEXT: f32 = 50.0;
/// Углы полос: доля толщины.
const BAR_CORNERS: f32 = 0.12;
/// Толщина линии: доля размера букв.
const LINE_WIDTH: f32 = 0.2;

impl Compound {
    /// Диаграмма, которую рисует эта графика.
    pub fn chart(&self) -> Option<&Chart> {
        self.chart.as_deref()
    }

    pub(in crate::model::project) fn with_chart(mut self, chart: Option<Chart>) -> Self {
        self.chart = chart.map(Box::new);
        self
    }
}

impl Project {
    /// Заводит в библиотеке диаграмму длиной `length`.
    pub(crate) fn add_chart(
        &mut self,
        name: &str,
        spec: ChartSpec,
        length: Time,
        knowledge: &Knowledge,
    ) -> Result<CompoundId, ClipOpError> {
        let spec = spec.within_limits();
        let rows = self.rows_of(&spec);
        if rows.is_empty() {
            return Err(ClipOpError::ChartHasNoNumbers);
        }
        let name = self.free_compound_name(name);
        let id = self.add_compound(name, Montage::default());
        if let Some(entry) = self.compounds.find_mut(id) {
            entry.length = length;
            entry.streams.video = true;
            entry.chart = Some(Box::new(Chart {
                spec: spec.clone(),
                rows: Vec::new(),
                clips: BTreeMap::new(),
            }));
        }
        self.redraw_chart(id, spec, rows, knowledge)?;
        Ok(id)
    }

    /// Меняет настройки диаграммы.
    pub(crate) fn edit_chart(
        &mut self,
        id: CompoundId,
        spec: ChartSpec,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let spec = spec.within_limits();
        let known = self.compound(id).and_then(Compound::chart);
        let known = known.ok_or(ClipOpError::CompoundNotFound)?;
        if known.spec == spec {
            return Ok(EditOutcome::Unchanged);
        }
        let rows = self.rows_of(&spec);
        // Чисел нет: настройка запомнится, а нарисованное останется.
        let rows = if rows.is_empty() {
            known.rows.clone()
        } else {
            rows
        };
        self.redraw_chart(id, spec, rows, knowledge)?;
        Ok(EditOutcome::Changed)
    }

    /// Приводит диаграммы к их таблицам.
    pub(in crate::model::project) fn refresh_charts(
        &mut self,
        knowledge: &Knowledge,
    ) -> Result<(), ClipOpError> {
        let charts = self.compounds().iter();
        let charts: Vec<_> = charts
            .filter_map(|entry| Some((entry.id(), entry.chart()?.clone())))
            .collect();
        for (id, chart) in charts {
            let rows = self.rows_of(&chart.spec);
            // Таблица опустела или числа из неё ушли: последняя картинка лучше пустого места.
            if rows != chart.rows && !rows.is_empty() {
                self.redraw_chart(id, chart.spec, rows, knowledge)?;
            }
        }
        Ok(())
    }

    /// Как зовут цвет диаграммы `entry`: по детали, которая им покрашена.
    pub fn chart_ink_name(&self, entry: &Compound, shade: Shade) -> Option<String> {
        let chart = entry.chart()?;
        let sequence = SequenceId::Compound(entry.id());
        let wears = |slot: &Slot| {
            let clip = chart.clips.get(slot);
            let clip = clip.and_then(|clip| self.clip_in(sequence, *clip));
            clip.is_some_and(|clip| clip.shades().contains(&shade))
        };
        let slots: Vec<Slot> = chart.clips.keys().copied().filter(wears).collect();
        let first = *slots.first()?;
        let is_alone = slots.len() == 1 && first.index == 0 && chart.rows.len() > 1;
        let name = match first.role {
            // Кусок кольца зовут по его строке. Кавычки сломали бы описание ручки.
            PartRole::Slice => {
                let name = chart.rows.get(first.index)?.name.trim();
                let is_plain = |sign: &char| !matches!(sign, '"' | '\\') && !sign.is_control();
                let name: String = name.chars().filter(is_plain).collect();
                return (!name.is_empty()).then_some(name);
            }
            PartRole::Bar if is_alone => "First one",
            PartRole::Bar if chart.spec.kind == ChartKind::Columns => "Columns",
            PartRole::Bar => "Bars",
            PartRole::Name | PartRole::Value => "Text",
            role => role.label(),
        };
        Some(name.to_owned())
    }

    pub(in crate::model::project) fn change_chart(
        &mut self,
        id: CompoundId,
        change: impl FnOnce(&mut Chart),
    ) {
        let entry = self.compounds.find_mut(id);
        if let Some(chart) = entry.and_then(|entry| entry.chart.as_deref_mut()) {
            change(chart);
        }
    }

    fn rows_of(&self, spec: &ChartSpec) -> Vec<ChartRow> {
        let table = spec.table.and_then(|table| self.tables().get(table));
        table.map_or_else(Vec::new, |table| chart_rows(spec, table))
    }

    /// Детали диаграммы в графике длиной `length`: вырасти они успевают все.
    fn planned(
        &self,
        id: CompoundId,
        spec: &ChartSpec,
        rows: &[ChartRow],
        length: Time,
    ) -> Vec<PlannedPart> {
        let frame = self.frame_inside(id);
        let mut parts = plan(spec, rows, &|text| words_width(text, spec.text_size, frame));
        squeeze_growth(&mut parts, length);
        parts
    }

    /// Приводит содержимое графики к этим настройкам и строкам.
    fn redraw_chart(
        &mut self,
        id: CompoundId,
        spec: ChartSpec,
        rows: Vec<ChartRow>,
        knowledge: &Knowledge,
    ) -> Result<(), ClipOpError> {
        let entry = self.compound(id).ok_or(ClipOpError::CompoundNotFound)?;
        let chart = entry.chart().ok_or(ClipOpError::CompoundNotFound)?.clone();
        let length = entry.length();
        let was = self.planned(id, &chart.spec, &chart.rows, length);
        let now = self.planned(id, &spec, &rows, length);
        let ends = |parts: &[PlannedPart]| {
            let ends = parts.iter().filter_map(|part| part.grows);
            let entrance = ends.map(|(_, _, end)| end).max()?;
            let exit = Time::ZERO;
            Some(EndLengths { entrance, exit })
        };
        // Свои края графики человек мог поставить сам.
        let keeps_ends = entry.ends != ends(&was);
        let span = TimeRange::new(Time::ZERO, length).map_err(|_| ClipOpError::CompoundNotFound)?;
        // Точка линии и цвет в списке кольца — разные вещи, хотя обе круглые: прежние уходят.
        let is_other_kind = chart.spec.kind != spec.kind;
        let is_stale = |part: &PlannedPart| is_other_kind && part.slot.role == PartRole::Dot;
        let (stale, was): (Vec<_>, Vec<_>) = was.into_iter().partition(is_stale);
        let done = self.in_sequence(SequenceId::Compound(id), |project| {
            let clips = project.erase_parts(chart.clips, &stale, &[], knowledge)?;
            let clips = project.erase_parts(clips, &was, &now, knowledge)?;
            project.redraw_parts(&spec, clips, &was, &now, span, knowledge)
        });
        let clips = done.map_err(|_| ClipOpError::CompoundNotFound)??;
        let knobs = chart_knobs(&clips);
        if let Some(entry) = self.compounds.find_mut(id) {
            if !keeps_ends {
                entry.ends = ends(&now);
            }
            let mut outside = std::mem::take(&mut entry.outside);
            for knob in knobs {
                match outside.iter_mut().find(|known| known.id == knob.id) {
                    Some(known) => known.sockets = knob.sockets,
                    None => outside.push(knob),
                }
            }
            entry.outside = outside;
        }
        self.change_chart(id, |chart| *chart = Chart { spec, rows, clips });
        Ok(())
    }

    /// Убирает детали плана `was`, которых нет в плане `now`.
    fn erase_parts(
        &mut self,
        mut clips: BTreeMap<Slot, ClipId>,
        was: &[PlannedPart],
        now: &[PlannedPart],
        knowledge: &Knowledge,
    ) -> Result<BTreeMap<Slot, ClipId>, ClipOpError> {
        // Деталь, которую человек убрал сам, не возвращается.
        clips.retain(|_, clip| self.clip(*clip).is_some());
        for part in was {
            if now.iter().any(|new| new.slot == part.slot) {
                continue;
            }
            if let Some(clip) = clips.remove(&part.slot) {
                let track = self.track_of_clip(clip).map(Track::id);
                self.delete_clips(&[clip], GapPolicy::Keep, LinkPolicy::IgnoreLinks, knowledge)?;
                self.remove_tracks(|known| Some(known.id()) == track);
            }
        }
        Ok(clips)
    }

    fn redraw_parts(
        &mut self,
        spec: &ChartSpec,
        mut clips: BTreeMap<Slot, ClipId>,
        was: &[PlannedPart],
        now: &[PlannedPart],
        span: TimeRange,
        knowledge: &Knowledge,
    ) -> Result<BTreeMap<Slot, ClipId>, ClipOpError> {
        let mut sorted: Vec<&PlannedPart> = now.iter().collect();
        sorted.sort_by_key(|part| part.slot);
        for part in sorted {
            let known = clips.get(&part.slot).copied();
            match (known, was.iter().find(|old| old.slot == part.slot)) {
                (Some(clip), Some(old)) => self.redraw_part(clip, old, part, knowledge)?,
                (None, Some(_)) => {}
                _ => {
                    let clip = self.draw_part(spec, part, &clips, span)?;
                    clips.insert(part.slot, clip);
                }
            }
        }
        // Соседи известны, когда все детали на месте.
        for part in now {
            let was = was.iter().find(|old| old.slot == part.slot);
            if was.is_some_and(|was| was.beside == part.beside) {
                continue;
            }
            let beside = part.beside.and_then(|(slot, side, gap)| {
                let pieces = vec![*clips.get(&slot)?];
                Some(Beside { pieces, side, gap })
            });
            if let Some(clip) = clips.get(&part.slot) {
                self.editable_clip_mut(*clip)?.beside = beside;
            }
        }
        Ok(clips)
    }

    /// Новая деталь. Вид она берёт у соседки той же роли: пятая полоса выглядит, как четвёртая.
    fn draw_part(
        &mut self,
        spec: &ChartSpec,
        part: &PlannedPart,
        clips: &BTreeMap<Slot, ClipId>,
        span: TimeRange,
    ) -> Result<ClipId, ClipOpError> {
        let frame = self.settings().material_frame();
        // Первая полоса и куски кольца окрашены по-своему: образцом они не служат.
        let own_ink = matches!(part.slot.role, PartRole::Slice | PartRole::Dot);
        let sample = clips
            .iter()
            .rev()
            .find(|(slot, _)| slot.role == part.slot.role && slot.index > 0 && !own_ink);
        let sample = sample.and_then(|(_, clip)| self.clip(*clip)).cloned();
        let mut clip = Clip::from_spec(&mut self.ids, fresh_part(spec, part, frame, span));
        if let Some(sample) = sample {
            clip.take_looks_of(&sample);
        }
        let id = clip.id();
        let number = self.tracks().len() as u32 + 1;
        let name = automatic_name(TrackKind::Text, number);
        let mut track = Track::new(self.ids.track(), TrackKind::Text, &name);
        track.clips.push(clip);
        // Верхняя дорожка стоит в списке первой, а роли идут снизу вверх.
        let beneath = clips.range(..part.slot).next_back();
        let beneath = beneath.and_then(|(_, clip)| self.track_of_clip(*clip).map(Track::id));
        let index = self
            .tracks()
            .iter()
            .position(|known| Some(known.id()) == beneath);
        let index = index.unwrap_or(self.tracks().len());
        self.tracks_mut().insert(index, track);
        self.grow_part(id, part)?;
        Ok(id)
    }

    /// Меняет у детали только то, что стало другим в плане.
    fn redraw_part(
        &mut self,
        clip: ClipId,
        was: &PlannedPart,
        now: &PlannedPart,
        knowledge: &Knowledge,
    ) -> Result<(), ClipOpError> {
        let known = self.editable_clip_mut(clip)?;
        let moved = now.place.minus(was.place);
        known.style.pos_x += moved.x;
        known.style.pos_y += moved.y;
        let regrows = was.grows != now.grows;
        if regrows {
            self.stop_growing(clip, was)?;
        }
        let known = self.editable_clip_mut(clip)?;
        match (&was.content, &now.content) {
            (PartContent::Words { .. }, PartContent::Words { .. }) => {
                self.rewrite_words(clip, &was.content, &now.content, knowledge)?;
            }
            (PartContent::Path(was), PartContent::Path(points)) => {
                if was != points
                    && let Some((path, middle)) = path_of(points)
                {
                    // Клип стоит серединой своего пути.
                    let moved = middle.minus(middle_of(was));
                    known.style.pos_x += moved.x;
                    known.style.pos_y += moved.y;
                    known.change_shape(|shape| {
                        shape.set_constant(ShapeKnob::Form.id(), &KnobValue::Form(path.form()));
                    });
                }
            }
            (was, now) => {
                let was = geometry(was);
                for (knob, value) in geometry(now) {
                    let old = was.iter().find(|(known, _)| *known == knob);
                    if let Some((_, old)) = old.filter(|(_, old)| *old != value) {
                        known.retarget(knob.id(), *old, value)?;
                    }
                }
            }
        }
        if regrows {
            self.grow_part(clip, now)?;
        }
        Ok(())
    }

    fn rewrite_words(
        &mut self,
        clip: ClipId,
        was: &PartContent,
        now: &PartContent,
        knowledge: &Knowledge,
    ) -> Result<(), ClipOpError> {
        let frame = self.settings().material_frame();
        let parts = |content: &PartContent| match content {
            PartContent::Words {
                text,
                size,
                hold,
                longest,
            } => Some((text.clone(), *size, *hold, longest_share(*longest, frame))),
            _ => None,
        };
        let Some((was, (text, size, hold, longest))) = parts(was).zip(parts(now)) else {
            return Ok(());
        };
        if was.0 != text {
            self.edit_clip_text(clip, TextEdit::Write(text), knowledge)?;
        }
        if was.2 != hold {
            self.edit_clip_text(clip, TextEdit::Align(alignment_of(hold)), knowledge)?;
            self.edit_clip_text(clip, TextEdit::Hold(Some(hold)), knowledge)?;
        }
        let mut values = Vec::new();
        if was.1 != size {
            values.push((TextParameter::Size, size));
        }
        if was.3 != longest {
            values.push((TextParameter::Longest, longest));
        }
        if !values.is_empty() {
            self.edit_clip_text(clip, TextEdit::Values(values), knowledge)?;
        }
        Ok(())
    }

    /// Ставит ключи, по которым деталь появляется.
    fn grow_part(&mut self, clip: ClipId, part: &PlannedPart) -> Result<(), ClipOpError> {
        let Some((grown, start, end)) = part.grows else {
            return Ok(());
        };
        let easing = match grown {
            // Точки линии ждут пера, а оно идёт с одной скоростью.
            Grown::Draw | Grown::Appear => EasingPreset::Linear,
            _ => EasingPreset::SmoothFinish,
        };
        for (parameter, value) in self.grown_knobs(clip, grown, part) {
            // Счётчику нужно число, а у надписи его может не быть.
            for (at, value) in [(start, 0.0), (end, value)] {
                self.set_clip_keyframe(clip, parameter, at, value)?;
            }
            self.set_clip_keyframe_easing(clip, parameter, start, easing.easing())?;
        }
        Ok(())
    }

    fn stop_growing(&mut self, clip: ClipId, part: &PlannedPart) -> Result<(), ClipOpError> {
        let Some((grown, ..)) = part.grows else {
            return Ok(());
        };
        for (parameter, value) in self.grown_knobs(clip, grown, part) {
            let known = self.editable_clip_mut(clip)?;
            known
                .change_track(parameter, TrackEdit::Clear)
                .map_err(ClipOpError::Keyframe)?;
            known.set_constant(parameter, &value.into());
        }
        Ok(())
    }

    /// Какие ручки растут и до каких значений.
    fn grown_knobs(
        &self,
        clip: ClipId,
        grown: Grown,
        part: &PlannedPart,
    ) -> Vec<(KeyframeParameter, f32)> {
        let knobs = geometry(&part.content);
        let of = |wanted: &[ShapeKnob]| {
            let knobs = knobs.iter().filter(|(knob, _)| wanted.contains(knob));
            knobs
                .map(|(knob, value)| (KeyframeParameter::Shape(knob.id()), *value))
                .collect()
        };
        match grown {
            Grown::Width => of(&[ShapeKnob::Width]),
            Grown::Height => of(&[ShapeKnob::Height]),
            Grown::Fan => of(&[ShapeKnob::Start, ShapeKnob::Sweep]),
            Grown::Draw => vec![(KeyframeParameter::Shape(ShapeKnob::DrawTo.id()), 100.0)],
            Grown::Appear => vec![(StyleParameter::Opacity.into(), 100.0)],
            Grown::Count => {
                let counts = self.clip(clip).and_then(Clip::text_presentation);
                let counts = counts.is_some_and(|text| text.style().counter.enabled);
                let knob = KeyframeParameter::Text(TextParameter::Counted);
                counts.then_some((knob, 100.0)).into_iter().collect()
            }
        }
    }
}

impl Clip {
    /// Ведёт ручку к новой длине. Её ключи растягиваются вместе с ней: движение остаётся прежним.
    fn retarget(&mut self, knob: Id, was: f32, now: f32) -> Result<(), ClipOpError> {
        let parameter = KeyframeParameter::Shape(knob);
        let keys: Vec<(Time, f32)> = self
            .shape()
            .and_then(|shape| shape.keyframes().track(knob))
            .map(|track| track.keys())
            .unwrap_or_default()
            .iter()
            .filter_map(|key| Some((key.at, key.value.number()?)))
            .collect();
        if keys.is_empty() {
            self.set_constant(parameter, &now.into());
            return Ok(());
        }
        let last = keys.len() - 1;
        for (index, (at, value)) in keys.into_iter().enumerate() {
            let value = if was.abs() > f32::EPSILON {
                value * now / was
            } else if index == last {
                now
            } else {
                value
            };
            self.upsert_key(parameter, at, &value.into())
                .map_err(ClipOpError::Keyframe)?;
        }
        Ok(())
    }

    /// Берёт у соседки цвет, шрифт и обводку. Размер, место и слова остаются свои.
    fn take_looks_of(&mut self, sample: &Self) {
        if let (Some(own), Some(theirs)) = (self.shape().cloned(), sample.shape().cloned()) {
            let geometry = [
                ShapeKnob::Width,
                ShapeKnob::Height,
                ShapeKnob::Start,
                ShapeKnob::Sweep,
                ShapeKnob::Form,
            ]
            .map(ShapeKnob::id);
            self.change_shape(|shape| {
                for (knob, value) in theirs.values() {
                    if !geometry.contains(knob) && own.knob(*knob).is_some() {
                        shape.set_constant(*knob, value);
                    }
                }
            });
        }
        if let (Some(own), Some(theirs)) = (&mut self.text_presentation, &sample.text_presentation)
        {
            let mut style = theirs.style().clone();
            style.room = own.style().room;
            style.counter = own.style().counter;
            style.format.alignment = own.style().format.alignment;
            **own = TextPresentation::new(own.kind(), style);
        }
    }
}

/// Последняя деталь дорастает не позже `length`: строк бывает много, а графика короткая.
fn squeeze_growth(parts: &mut [PlannedPart], length: Time) {
    let ends = parts.iter().filter_map(|part| part.grows);
    let Some(last) = ends
        .map(|(_, _, end)| end)
        .max()
        .filter(|end| *end > length)
    else {
        return;
    };
    let squeezed = |at: Time| {
        let ticks = i128::from(at.ticks()) * i128::from(length.ticks());
        // Доля не длиннее самой графики, поэтому в тики она помещается.
        Time::from_ticks((ticks / i128::from(last.ticks())) as i64)
    };
    for (_, start, end) in parts.iter_mut().filter_map(|part| part.grows.as_mut()) {
        (*start, *end) = (squeezed(*start), squeezed(*end));
    }
}

/// Числа детали, которые приходят из таблицы.
fn geometry(content: &PartContent) -> Vec<(ShapeKnob, f32)> {
    match *content {
        PartContent::Box { width, height } => {
            vec![(ShapeKnob::Width, width), (ShapeKnob::Height, height)]
        }
        PartContent::Slice { size, start, sweep } => vec![
            (ShapeKnob::Width, size),
            (ShapeKnob::Height, size),
            (ShapeKnob::Start, start),
            (ShapeKnob::Sweep, sweep),
        ],
        PartContent::Dot { size } => vec![(ShapeKnob::Width, size), (ShapeKnob::Height, size)],
        PartContent::Path(_) | PartContent::Words { .. } => Vec::new(),
    }
}

/// Середина прямоугольника вокруг точек.
fn middle_of(points: &[MaskVector]) -> MaskVector {
    let Some(first) = points.first().copied() else {
        return MaskVector::ZERO;
    };
    let (least, most) = points.iter().fold((first, first), |(least, most), point| {
        (
            MaskVector::new(least.x.min(point.x), least.y.min(point.y)),
            MaskVector::new(most.x.max(point.x), most.y.max(point.y)),
        )
    });
    least.plus(most).times(0.5)
}

/// Путь от своей середины и место этой середины. `None` — из таких точек линии не выйдет.
fn path_of(points: &[MaskVector]) -> Option<(PenPath, MaskVector)> {
    let middle = middle_of(points);
    let corners = points
        .iter()
        .map(|point| ContourPoint::corner(point.minus(middle)));
    Some((PenPath::new(corners.collect())?, middle))
}

/// Ширина надписи шрифтом диаграммы.
fn words_width(text: &str, size: f32, frame: FrameSize) -> f32 {
    // Клип на дорожку не ложится: меряют только его буквы.
    let Ok(span) = TimeRange::new(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND)) else {
        return 0.0;
    };
    let spec = words_spec(text, size, PivotSpot::LEFT, None, frame, span);
    let clip = Clip::from_spec(&mut IdAllocator::default(), spec);
    ruler::words_width(&clip, frame).unwrap_or(0.0)
}

fn longest_share(longest: f32, frame: FrameSize) -> f32 {
    longest / frame.width() as f32 * 100.0
}

const fn alignment_of(hold: PivotSpot) -> TextAlignment {
    match hold.sides() {
        [-1, _] => TextAlignment::Left,
        [1, _] => TextAlignment::Right,
        _ => TextAlignment::Center,
    }
}

/// `longest` — предел ширины строки. `None` — без предела.
fn words_spec(
    text: &str,
    size: f32,
    hold: PivotSpot,
    longest: Option<f32>,
    frame: FrameSize,
    span: TimeRange,
) -> ClipSpec {
    let mut title = TextPresentation::title();
    let mut style = title.style().clone();
    style.format.size = size;
    style.format.font.weight = VALUE_WEIGHT;
    style.format.alignment = alignment_of(hold);
    style.room.hold = Some(hold);
    match longest {
        Some(longest) => {
            style.room.overflow = Overflow::Shrink;
            // У совсем узкой диаграммы места меньше, чем разрешает ручка: файл всё равно открылся бы с её пределом.
            TextParameter::Longest.write(&mut style, longest_share(longest, frame));
            style.room.smallest = SMALLEST_TEXT;
            style.room.most_lines = 1.0;
        }
        None => style.room.overflow = Overflow::Free,
    }
    title = TextPresentation::new(title.kind(), style);
    let mut spec = ClipSpec::text(text, text, span);
    spec.text_presentation = Some(Box::new(title));
    spec
}

/// Новая деталь с заводским видом.
fn fresh_part(spec: &ChartSpec, part: &PlannedPart, frame: FrameSize, span: TimeRange) -> ClipSpec {
    let Slot { role, index } = part.slot;
    let ink = |index: usize| spec.ink.of(index).color();
    let filled = |kind: ShapeKind, color: [f32; 4]| {
        let mut shape = Shape::new(kind);
        shape.set_constant(ShapeKnob::FillColor.id(), &KnobValue::Color(color));
        for (knob, value) in geometry(&part.content) {
            shape.set_constant(knob.id(), &value.into());
        }
        shape
    };
    let mut place = part.place;
    let shape = match (&part.content, role) {
        (PartContent::Box { .. }, PartRole::Axis) => {
            filled(ShapeKind::Rectangle, spec.ink.axis.color())
        }
        (PartContent::Box { .. }, _) => {
            // Первая полоса выделена, остальные одинаковые.
            let mut shape = filled(ShapeKind::Rectangle, ink(index.min(1)));
            let corners = (spec.thickness * BAR_CORNERS).round();
            shape.set_constant(ShapeKnob::Corners.id(), &corners.into());
            shape
        }
        (PartContent::Slice { .. }, _) => {
            let mut shape = filled(ShapeKind::Ellipse, ink(index));
            shape.set_constant(ShapeKnob::Hole.id(), &HOLE.into());
            shape
        }
        (PartContent::Dot { .. }, _) => {
            let is_line = spec.kind == ChartKind::Line;
            filled(ShapeKind::Ellipse, ink(if is_line { 0 } else { index }))
        }
        (PartContent::Path(points), _) => {
            let Some((path, middle)) = path_of(points) else {
                return ClipSpec::shape(Shape::new(ShapeKind::Line), span);
            };
            place = place.plus(middle);
            let mut shape = Shape::penned(path, false, frame);
            shape.set_constant(ShapeKnob::OutlineColor.id(), &KnobValue::Color(ink(0)));
            let width = (spec.text_size * LINE_WIDTH).round().max(1.0);
            shape.set_constant(ShapeKnob::OutlineWidth.id(), &width.into());
            shape
        }
        (
            PartContent::Words {
                text,
                size,
                hold,
                longest,
            },
            _,
        ) => {
            let mut words = words_spec(text, *size, *hold, Some(*longest), frame, span);
            if let Some(title) = &mut words.text_presentation {
                let mut style = title.style().clone();
                if role == PartRole::Name {
                    style.format.font.weight = TEXT_WEIGHT;
                }
                style.counter = TextCounter {
                    enabled: role == PartRole::Value && can_count(text),
                    ..TextCounter::default()
                };
                **title = TextPresentation::new(title.kind(), style);
            }
            return words.with_style(standing_at(place));
        }
    };
    let name = format!("{} {}", role.label(), index + 1);
    ClipSpec {
        name,
        ..ClipSpec::shape(shape, span).with_style(standing_at(place))
    }
}

fn standing_at(place: MaskVector) -> ClipStyle {
    ClipStyle {
        pos_x: place.x,
        pos_y: place.y,
        ..ClipStyle::default()
    }
}

/// Ручки, которые диаграмма показывает снаружи: каждая ведёт все детали одной роли. Цвета графика и так отдаёт
/// наружу сама.
fn chart_knobs(clips: &BTreeMap<Slot, ClipId>) -> Vec<OutsideKnob> {
    let wanted = [
        (
            "chart-corners",
            "Corners",
            PartRole::Bar,
            ShapeKnob::Corners,
        ),
        (
            "chart-line",
            "Line width",
            PartRole::Line,
            ShapeKnob::OutlineWidth,
        ),
        ("chart-hole", "Hole", PartRole::Slice, ShapeKnob::Hole),
    ];
    let knobs = wanted.into_iter().filter_map(|(id, name, role, knob)| {
        let what = OutsideWhat::Knob(KeyframeParameter::Shape(knob.id()));
        let owners = clips.iter().filter(|(slot, _)| slot.role == role);
        let sockets: Vec<_> = owners
            .map(|(_, clip)| Socket { clip: *clip, what })
            .collect();
        (!sockets.is_empty()).then_some(OutsideKnob {
            id: Id::new(id)?,
            name: Some(name.to_owned()),
            sockets,
            is_shown: true,
        })
    });
    knobs.collect()
}

#[cfg(test)]
#[path = "chart_tests.rs"]
mod tests;
