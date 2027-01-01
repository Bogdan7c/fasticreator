//! Копии клипа: одна картинка, повторённая много раз. На таймлайне это по-прежнему один клип.
//!
//! Документ хранит только ручки. Где стоит каждая копия, считает видеокарта, а процессору достаются
//! несколько крайних для рамки выделения.
mod zones;

pub use zones::{MOST_ZONES, Zone, ZoneKnob, ZoneNumber, ZoneShape};

use super::{
    clip_style::ClipStyle,
    difference::{Compare, Detail, DocumentObject, Property, changed_knobs, compares},
    ids::ClipId,
    keyframe::{KeyframeError, KnobKeyframes, TrackEdit, settled},
    lead::PerCopy,
    mask::MaskVector,
    settings::FrameSize,
    time::Time,
};
use crate::model::inherit::{Inherit, Way, pick, pick_each};
use crate::model::marks::Marks;
use crate::model::wanted::{Picked, Wanted};
use crate::model::weight::weighs;
use effect_catalog::KnobValues;
use property::{Id, Knob, KnobValue, description, holds};
use std::sync::LazyLock;

/// Описания в том же порядке, что в `knobs.toml`.
#[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
static KNOBS: LazyLock<Vec<Knob>> = LazyLock::new(|| {
    description::read_list(include_str!("knobs.toml"))
        .unwrap_or_else(|error| panic!("описание копий не читается: {error}"))
});

/// Чем управляет ручка копий. Порядок тот же, что в `knobs.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopiesKnob {
    Arrange,
    Columns,
    Rows,
    Spacing,
    Count,
    Slide,
    Radius,
    Arc,
    Start,
    Along,
    EachShift,
    EachTurn,
    EachSize,
    EachOpacity,
    NextShift,
    NextTurn,
    NextSize,
    NextOpacity,
    RandomShift,
    RandomTurn,
    RandomSize,
    RandomOpacity,
    Seed,
}

impl CopiesKnob {
    pub fn knob(self) -> &'static Knob {
        &KNOBS[self as usize]
    }

    pub fn id(self) -> Id {
        self.knob().id()
    }

    /// Все ручки, видны они сейчас или нет.
    pub fn all() -> &'static [Knob] {
        &KNOBS
    }

    /// Всё, что в этих ручках мерят пикселями клипа, и размер копии: вместе они и есть масштаб стены.
    pub const LENGTHS: [Self; 6] = [
        Self::Spacing,
        Self::Radius,
        Self::EachShift,
        Self::NextShift,
        Self::RandomShift,
        Self::EachSize,
    ];

    /// Ручки, у которых формула вправе дать каждой копии своё значение.
    pub const EACH: [Self; 4] = [
        Self::EachShift,
        Self::EachTurn,
        Self::EachSize,
        Self::EachOpacity,
    ];

    pub fn is_each(id: Id) -> bool {
        Self::EACH.iter().any(|knob| knob.id() == id)
    }

    /// Описание ручки самих копий, без зон.
    fn described(id: Id) -> Option<&'static Knob> {
        KNOBS.iter().find(|knob| knob.id() == id)
    }
}

/// Описание ручки копий или любой их зоны.
pub fn described(id: Id) -> Option<&'static Knob> {
    let zone = || ZoneKnob::from_id(id).map(|(_, knob)| knob.knob());
    CopiesKnob::described(id).or_else(zone)
}

/// Как копии стоят.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopiesArrange {
    Grid,
    Circle,
    /// Вдоль края или линии другой фигуры.
    Path,
    /// Сеткой внутри неё.
    Fill,
}

impl CopiesArrange {
    /// Нужна ли такой расстановке чужая фигура.
    pub const fn needs_guide(self) -> bool {
        matches!(self, Self::Path | Self::Fill)
    }

    /// Расстановка, которую называет значение ручки.
    pub fn named(id: Id) -> Self {
        match id.as_str() {
            "circle" => Self::Circle,
            "path" => Self::Path,
            "fill" => Self::Fill,
            _ => Self::Grid,
        }
    }
}

/// Копии клипа вместе с их ключами.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Copies {
    values: KnobValues,
    keyframes: KnobKeyframes,
    /// Клип с фигурой, вдоль которой или внутри которой стоят копии; разрезанный — всеми кусками. Пусто —
    /// фигуру не выбрали.
    guide: Vec<ClipId>,
    zones: Marks<ZoneNumber>,
}

essence::essence! {
    struct Copies { values, keyframes, guide, zones }
}

compares!(Copies { guide; values, keyframes, zones });

impl Inherit for Copies {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        Self {
            values: pick_each(&self.values, &then.values, &now.values),
            keyframes: self
                .keyframes
                .inherited(&then.keyframes, &now.keyframes, way),
            guide: pick(&self.guide, &then.guide, &now.guide),
            zones: self.zones.inherited(&then.zones, &now.zones, way),
        }
    }
}

/// Сами копии вид добавляет или убирает целиком, а ручки меняет по одной.
impl Inherit for Option<Copies> {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        match (self, then, now) {
            (Some(own), Some(then), Some(now)) => Some(own.inherited(then, now, way)),
            _ => pick(self, then, now),
        }
    }
}

/// Сколько копий стоит поперёк и вниз сразу после включения.
const FIRST_COLUMNS: f32 = 5.0;
const FIRST_ROWS: f32 = 3.0;
/// Столько же, но у картинки во весь кадр: из видео сразу выходит стена экранов.
const FULL_FRAME_SIDE: f32 = 3.0;
/// Какую часть места копия занимает сама; остальное — промежуток до соседней.
const FILLED_SHARE: f32 = 0.8;

impl Copies {
    pub(in crate::model) fn part_labels(&mut self, base: Option<&Self>) {
        self.zones.part_labels(base.map(|base| &base.zones));
    }

    /// Берёт у `now` выбранное у копий клипа `clip`: их ручки, фигуру и зоны.
    pub(in crate::model) fn take_all(&mut self, now: &Self, clip: ClipId, picked: Picked<'_>) {
        let object = |zone| DocumentObject::Zone { clip, zone };
        self.zones.take(&now.zones, object, picked);
        let owner = |knob| ZoneKnob::from_id(knob).map(|(zone, _)| object(zone));
        let has = |property| picked.takes_in_part(clip, "copies", property, owner);
        let wanted = Wanted::of(&has);
        self.take(now, wanted);
        wanted.put_values(&mut self.values, &now.values);
        self.keyframes.take(&now.keyframes, |knob| knob, wanted);
    }

    /// Все отличия от `before`, вместе с ручками. Сами зоны сюда не входят.
    pub(in crate::model) fn all_changes_since(
        &self,
        before: &Self,
        detail: Detail,
    ) -> Vec<Property> {
        let knobs = changed_knobs(
            [&before.values, &self.values],
            [&before.keyframes, &self.keyframes],
            detail,
        );
        self.changed_since(before)
            .into_iter()
            .chain(knobs)
            .collect()
    }

    /// Копии картинки размером `picture` так, чтобы все поместились в `frame`. Оба размера — в точках
    /// клипа.
    pub fn fitting(picture: MaskVector, frame: MaskVector) -> Self {
        let mut fresh = Self::default();
        let step = picture.times(1.0 / FILLED_SHARE);
        let is_sound = |side: MaskVector| {
            side.x.is_finite() && side.y.is_finite() && side.x > 0.0 && side.y > 0.0
        };
        if !is_sound(step) || !is_sound(frame) {
            return fresh;
        }
        let fits = |frame: f32, step: f32, most: f32| (frame / step).floor().clamp(1.0, most);
        let mut columns = fits(frame.x, step.x, FIRST_COLUMNS);
        let mut rows = fits(frame.y, step.y, FIRST_ROWS);
        let mut size = 1.0;
        if columns * rows < 2.0 {
            (columns, rows) = (FULL_FRAME_SIDE, FULL_FRAME_SIDE);
            size = (frame.x / (step.x * columns)).min(frame.y / (step.y * rows));
        }
        let spacing = step.times(size);
        let around = spacing.x.max(spacing.y) * CopiesKnob::Count.default_number();
        let radius = (around / std::f32::consts::TAU).min(frame.x.min(frame.y) * 0.4);
        let whole = |value: f32| KnobValue::Number(value.round());
        for (knob, value) in [
            (CopiesKnob::Columns, whole(columns)),
            (CopiesKnob::Rows, whole(rows)),
            (
                CopiesKnob::Spacing,
                KnobValue::Vector2([spacing.x.round(), spacing.y.round()]),
            ),
            (CopiesKnob::Radius, whole(radius)),
            (CopiesKnob::EachSize, whole(size * 100.0)),
        ] {
            fresh.set_constant(knob.id(), &value);
        }
        fresh
    }

    /// Первые копии клипа, у которого видно `picture` в его точках: промежутки растут вместе с клипом, поэтому и кадр
    /// меряют его точками.
    pub fn fitting_clip(picture: MaskVector, frame: FrameSize, style: &ClipStyle) -> Self {
        // Масштаб — в процентах; у клипа, сжатого в точку, кадр был бы бесконечным.
        let own = |side: u32, percent: f32| side as f32 * 100.0 / percent.max(1.0);
        let frame = MaskVector::new(
            own(frame.width(), style.scale_x()),
            own(frame.height(), style.scale_y()),
        );
        Self::fitting(picture, frame)
    }

    /// Копии из файла. Чужие и негодные значения не остаются.
    pub fn restored(
        saved: &KnobValues,
        mut keyframes: KnobKeyframes,
        guide: Vec<ClipId>,
        zones: impl IntoIterator<Item = (ZoneNumber, u64)>,
    ) -> Self {
        let mut fresh = Self {
            guide,
            zones: Marks::restored(zones, MOST_ZONES),
            ..Self::default()
        };
        for (key, value) in saved {
            fresh.set_constant(*key, value);
        }
        keyframes.retain(|key| fresh.knob(key).is_some());
        fresh.keyframes = keyframes;
        fresh
    }

    /// Описание ручки копий или их зоны. `None` — такой здесь нет.
    pub fn knob(&self, key: Id) -> Option<&'static Knob> {
        CopiesKnob::described(key).or_else(|| {
            let (zone, knob) = ZoneKnob::from_id(key)?;
            self.zones.contains(zone).then(|| knob.knob())
        })
    }

    /// Название ручки для списка ключей: там не видно, чья она, а «Turn» у копий не один.
    pub fn knob_label(&self, id: Id) -> Option<String> {
        if let Some((zone, knob)) = ZoneKnob::from_id(id) {
            return Some(format!("{}: {}", self.zone_name(zone), knob.knob().name()));
        }
        let knob = CopiesKnob::described(id)?;
        Some(match knob.group() {
            Some(group) => format!("Copies: {}, {}", knob.name(), group.to_lowercase()),
            None => format!("Copies: {}", knob.name()),
        })
    }

    /// Имена всех ручек, видны они сейчас или нет.
    pub fn knob_ids(&self) -> Vec<Id> {
        let own = CopiesKnob::all().iter().map(Knob::id);
        let zones = self.zones();
        let zones = zones.flat_map(|zone| ZoneKnob::ALL.map(|knob| knob.id(zone)));
        own.chain(zones).collect()
    }

    pub fn guide(&self) -> &[ClipId] {
        &self.guide
    }

    pub(crate) const fn guide_mut(&mut self) -> &mut Vec<ClipId> {
        &mut self.guide
    }

    pub const fn values(&self) -> &KnobValues {
        &self.values
    }

    pub const fn keyframes(&self) -> &KnobKeyframes {
        &self.keyframes
    }

    pub(crate) const fn keyframes_mut(&mut self) -> &mut KnobKeyframes {
        &mut self.keyframes
    }

    pub fn constant(&self, key: Id) -> Option<KnobValue> {
        let knob = self.knob(key)?;
        let own = self.values.get(&key).cloned();
        Some(own.unwrap_or_else(|| knob.default()))
    }

    pub fn value_at(&self, key: Id, at: Time) -> Option<KnobValue> {
        let (knob, own) = (self.knob(key)?, self.constant(key)?);
        Some(self.keyframes.settle(key, knob, &own, at))
    }

    /// Формула, у которой каждая копия получает свой ответ, с числами на момент `at` клипа длиной `length`.
    /// `None` — ответ у всех один.
    pub fn per_copy_at(&self, knob: CopiesKnob, at: Time, length: Time) -> Option<PerCopy> {
        let id = knob.id();
        let lead = self.keyframes.lead(id)?;
        // Своё значение формулы — то, что было бы без неё.
        let own = self.constant(id)?;
        let track = self.keyframes.track(id);
        let base = settled(knob.knob(), &own, track, None, at);
        lead.per_copy(&base, (at, length))
    }

    fn settled(&self, knob: CopiesKnob, at: Time) -> KnobValue {
        let value = self.value_at(knob.id(), at);
        value.unwrap_or_else(|| knob.knob().default())
    }

    pub fn number_at(&self, knob: CopiesKnob, at: Time) -> f32 {
        self.settled(knob, at).number().unwrap_or_default()
    }

    pub fn vector_at(&self, knob: CopiesKnob, at: Time) -> MaskVector {
        match self.settled(knob, at).vector() {
            Some(&[x, y]) => MaskVector::new(x, y),
            _ => MaskVector::ZERO,
        }
    }

    pub fn flag_at(&self, knob: CopiesKnob, at: Time) -> bool {
        self.settled(knob, at) == KnobValue::Flag(true)
    }

    pub fn arrange_at(&self, at: Time) -> CopiesArrange {
        match self.settled(CopiesKnob::Arrange, at) {
            KnobValue::Choice(id) => CopiesArrange::named(id),
            _ => CopiesArrange::Grid,
        }
    }

    /// Ручки, которые сейчас на что-то влияют.
    pub fn shown_knobs(&self, at: Time) -> Vec<&'static Knob> {
        let value_of = |knob: &Knob| {
            let value = self.value_at(knob.id(), at);
            value.unwrap_or_else(|| knob.default())
        };
        let knobs = KNOBS.iter();
        knobs
            .filter(|knob| holds(&KNOBS, knob.shown_when(), &value_of))
            .collect()
    }

    /// Делает стену в `share` раз больше вместе с самими копиями. Ключей не трогает.
    pub(crate) fn grow(&mut self, share: f32) {
        for knob in CopiesKnob::LENGTHS {
            let grown = match self.settled(knob, Time::ZERO) {
                KnobValue::Number(own) => KnobValue::Number(own * share),
                KnobValue::Vector2(own) => KnobValue::Vector2(own.map(|side| side * share)),
                // Других видов среди размеров нет.
                other => other,
            };
            self.set_constant(knob.id(), &grown);
        }
        for zone in self.zones().collect::<Vec<_>>() {
            for knob in [ZoneKnob::Radius, ZoneKnob::Sides, ZoneKnob::Shift] {
                let key = knob.id(zone);
                let grown = match self.constant(key) {
                    Some(KnobValue::Number(own)) => KnobValue::Number(own * share),
                    Some(KnobValue::Vector2(own)) => {
                        KnobValue::Vector2(own.map(|side| side * share))
                    }
                    _ => continue,
                };
                self.set_constant(key, &grown);
            }
        }
    }

    pub(crate) fn set_constant(&mut self, key: Id, value: &KnobValue) {
        let Some(knob) = self.knob(key) else {
            return;
        };
        let Some(value) = knob.accepted(value) else {
            return;
        };
        if value == knob.default() {
            self.values.remove(&key);
        } else {
            self.values.insert(key, value);
        }
    }

    pub(crate) fn upsert_key(
        &mut self,
        key: Id,
        at: Time,
        value: &KnobValue,
    ) -> Result<(), KeyframeError> {
        let knob = self.knob(key).ok_or(KeyframeError::ParameterNotAnimated)?;
        // Описание у всех зон одно, а ключи у каждой свои: дорожку называет имя ручки.
        let own = knob.clone().called(key, knob.name());
        self.keyframes.upsert_knob(&own, at, value)
    }

    pub(crate) fn change_track(&mut self, key: Id, edit: TrackEdit) -> Result<(), KeyframeError> {
        let knob = self.knob(key);
        self.keyframes.change_knob(key, knob, edit)
    }

    /// Останавливает анимацию на том, что видно в момент `at`.
    pub(crate) fn freeze_at(&mut self, at: Time) {
        let moving: Vec<Id> = self.keyframes.moving().collect();
        for key in moving {
            if let Some(value) = self.value_at(key, at) {
                self.set_constant(key, &value);
            }
        }
        self.keyframes = KnobKeyframes::default();
    }
}

impl CopiesKnob {
    fn default_number(self) -> f32 {
        self.knob().default().number().unwrap_or_default()
    }
}

weighs!(Copies {
    heap: [values, keyframes, zones],
    lists: [guide],
    plain: [],
    shared: [],
});

#[cfg(test)]
mod tests;
