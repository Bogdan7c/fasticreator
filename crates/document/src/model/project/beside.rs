//! Кто за кем стоит: связь «рядом» и правки, которые собирают клипы в ряд или столбик.
use super::{
    Clip, ClipContent, ClipOpError, ClipSights, EditOutcome, LaidArea, Project,
    belongs::has_lost_pieces, leaning::Aspect, sights::Stage, standing,
};
use crate::model::{
    beside::{Beside, GAP_LIMIT, Side},
    clip_style::ClipStyle,
    ids::ClipId,
    knowledge::Knowledge,
    mask::MaskVector,
    ruler,
    time::Time,
};
use std::{collections::HashSet, sync::Arc};

/// Как выстроить клипы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineUp {
    /// Слева направо.
    Row,
    /// Сверху вниз.
    Column,
}

impl LineUp {
    const fn side(self) -> Side {
        match self {
            Self::Row => Side::RightOf,
            Self::Column => Side::Below,
        }
    }

    const fn along(self, place: MaskVector) -> f32 {
        match self {
            Self::Row => place.x,
            Self::Column => place.y,
        }
    }
}

impl Clip {
    /// За кем клип стоит. `None` — сам по себе.
    pub fn beside(&self) -> Option<&Beside> {
        self.beside.as_ref()
    }

    /// Может ли клип стоять в ряду: размер есть у того, что рисует сам редактор.
    pub fn has_drawn_size(&self) -> bool {
        matches!(
            self.content,
            ClipContent::Text { .. } | ClipContent::Shape(_)
        )
    }

    /// Вид клипа `own` на своём месте в ряду, пока его никто не несёт.
    pub(super) fn lined_up(&self, own: ClipStyle, at: Time, sights: &ClipSights) -> ClipStyle {
        let by = self.line_shift(&own, at, sights);
        moved(own, by)
    }

    /// Обратно к [`Self::lined_up`].
    pub(super) fn out_of_line(&self, shown: ClipStyle, at: Time, sights: &ClipSights) -> ClipStyle {
        let own = self.evaluated_style_at(at);
        let by = self.line_shift(&own, at, sights);
        moved(shown, by.times(-1.0))
    }

    fn line_shift(&self, own: &ClipStyle, at: Time, sights: &ClipSights) -> MaskVector {
        let shift = || {
            let beside = self.beside.as_ref()?;
            // Плашка, которая ловит чужой титр по кадру, стоит там, где он: в ряд её не поставить.
            if self.hugs_strangers(at, sights) {
                return None;
            }
            let neighbour = sights.neighbour.as_ref()?.piece_at(at)?;
            let their = if self.rides_with(&neighbour.clip) {
                neighbour.in_line_at(at)?
            } else {
                self.area_beneath(neighbour, at, sights)?
            };
            Some(beside.shift(&their, &self.area_to_line_up(own, at, sights)?))
        };
        if self.beside.is_none() {
            return MaskVector::ZERO;
        }
        // Соседа не видно, мерить нечего или ответа ждёт сам клип: он стоит там, где его поставили.
        let shift = standing::ask_once(self.id(), shift).flatten();
        shift.unwrap_or(MaskVector::ZERO)
    }

    /// Облегает ли клип титры, которые на нём не стоят: едут сами или равняются на чужой ряд.
    fn hugs_strangers(&self, at: Time, sights: &ClipSights) -> bool {
        let mut titles = sights.wrapped.iter().filter_map(|title| title.piece_at(at));
        titles.any(|title| title.sights.carried_up_to != Some(self.id()))
    }

    /// Где сосед, который едет не так, как этот клип, стоял бы у этого клипа под ним: его видимое место без
    /// того, что несёт сам клип.
    fn area_beneath(&self, neighbour: &Arc<Stage>, at: Time, own: &ClipSights) -> Option<LaidArea> {
        let moment = neighbour.clip.nearest_moment(at);
        let area = neighbour.drawn_at(moment)?;
        let style = neighbour.style_at(moment);
        let (carry, hitch) = (self.carry_at(at, own), self.hitch_at(at, own));
        let beneath = |corner| {
            let shown = style.on_frame(corner);
            let shown = hitch.map_or(shown, |hitch| hitch.place_for_shown(shown));
            carry
                .as_ref()
                .map_or(shown, |carry| carry.place_for_shown(shown))
        };
        LaidArea::around(area.corners().map(beneath))
    }

    /// Ближайший к `at` момент, когда клип на экране. Клип, которого сейчас нет, меряют в нём: ряд не прыгает
    /// от того, что одна строка появляется позже другой.
    pub(super) fn nearest_moment(&self, at: Time) -> Time {
        let last = Time::from_ticks(self.end().ticks() - 1);
        at.clamp(self.start(), last.max(self.start()))
    }

    /// Место клипа в кадре вместе с его местом в ряду, но без родителя и предмета: сосед и клип едут за
    /// ними одинаково.
    pub(super) fn area_in_line(&self, at: Time, sights: &ClipSights) -> Option<LaidArea> {
        let at = self.nearest_moment(at);
        let style = self.lined_up(self.evaluated_style_at(at), at, sights);
        self.area_with(&style, at, sights)
    }

    /// Место самого клипа, которым он равняется на соседа: см. [`area_to_line_up`](Self::area_to_line_up).
    fn own_place_in_line(&self, at: Time, sights: &ClipSights) -> Option<LaidArea> {
        let at = self.nearest_moment(at);
        let style = self.lined_up(self.evaluated_style_at(at), at, sights);
        self.area_to_line_up(&style, at, sights)
    }

    /// Рамка, по которой клип сам встаёт в ряд. Концы линии берут там, где их нарисовали: куда их уведёт предмет или верёвка, видно, только когда клип уже
    /// встал, и мерить по уведённым значило бы ждать самого себя.
    fn area_to_line_up(
        &self,
        style: &ClipStyle,
        at: Time,
        sights: &ClipSights,
    ) -> Option<LaidArea> {
        if !self.has_led_ends() {
            return self.area_with(style, at, sights);
        }
        let area = self.area_before_ends_are_led(self.nearest_moment(at))?;
        LaidArea::around(area.corners().map(|corner| style.on_frame(corner)))
    }

    fn area_with(&self, style: &ClipStyle, at: Time, sights: &ClipSights) -> Option<LaidArea> {
        let at = self.nearest_moment(at);
        let area = ruler::drawn_area(self, at, sights)?;
        LaidArea::around(area.corners().map(|corner| style.on_frame(corner)))
    }

    /// Новый просвет. `None` — прежний.
    pub(super) fn keep_gap(&mut self, gap: Option<f32>) {
        if let Some((beside, gap)) = self.beside.as_mut().zip(gap) {
            beside.gap = gap;
        }
    }

    /// Клип скопировали вместе с соседом: копия стоит за копией.
    pub(super) fn move_beside(&mut self, copy_of: impl Fn(ClipId) -> Option<ClipId>) {
        if let Some(beside) = &mut self.beside {
            let copies: Vec<ClipId> = beside.pieces.iter().copied().filter_map(copy_of).collect();
            if !copies.is_empty() {
                beside.pieces = copies;
            }
        }
    }
}

fn moved(mut style: ClipStyle, by: MaskVector) -> ClipStyle {
    style.pos_x += by.x;
    style.pos_y += by.y;
    style
}

impl Project {
    /// Клипы, за которыми этот может стоять: видны с ним в одно время, имеют размер и сами от него не
    /// зависят.
    pub fn neighbours_for(&self, clip: ClipId) -> Vec<&Clip> {
        let Some(own) = self.clip(clip).filter(|clip| clip.has_drawn_size()) else {
            return Vec::new();
        };
        // Сосед, который сам зависит от этого клипа, не годится: встань тот рядом, вышел бы круг.
        let waiting = self.waiting_for((Aspect::Place, clip), None);
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        clips
            .filter(|other| other.has_drawn_size() && other.id() != clip)
            .filter(|other| other.start() < own.end() && own.start() < other.end())
            .filter(|other| {
                let asked = self.asked_of_neighbour(clip, other.id());
                asked.iter().all(|node| !waiting.contains(node))
            })
            .collect()
    }

    /// Связь, с которой клип останется там, где он сейчас: сторона та, с которой просвет шире, а просвет —
    /// какой есть. Клипы, лежащие внахлёст, встанут вплотную.
    pub fn beside_now(
        &self,
        clip: ClipId,
        neighbour: ClipId,
        at: Time,
        knowledge: &Knowledge,
    ) -> Option<Beside> {
        let sights = |id| self.sights_of(id, knowledge);
        let mine = self.clip(clip)?.own_place_in_line(at, &sights(clip))?;
        let their = self.clip(neighbour)?.area_in_line(at, &sights(neighbour))?;
        let gaps = Side::ALL.map(|side| (side, side.gap_between(&their, &mine)));
        let (side, gap) = gaps
            .into_iter()
            .max_by(|one, other| one.1.total_cmp(&other.1))?;
        Some(Beside {
            pieces: vec![neighbour],
            side,
            gap: gap.round().clamp(0.0, GAP_LIMIT),
        })
    }

    /// Ставит клип за соседа или, без него, оставляет там, где он сейчас. `seen_at` — момент, в который
    /// смотрят на кадр: в нём отпущенный клип не сдвинется.
    pub(crate) fn set_clip_beside(
        &mut self,
        clip: ClipId,
        beside: Option<Beside>,
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        if known.beside == beside {
            return Ok(EditOutcome::Unchanged);
        }
        if let Some(wanted) = &beside {
            let offered = self.neighbours_for(clip);
            let old = known.beside.as_ref().map_or(&[][..], |old| &old.pieces);
            let fits = |piece: &ClipId| {
                old.contains(piece) || offered.iter().any(|known| known.id() == *piece)
            };
            let is_sound = wanted.gap.is_finite() && wanted.gap.abs() <= GAP_LIMIT;
            if wanted.pieces.is_empty() || !is_sound || !wanted.pieces.iter().all(fits) {
                return Err(ClipOpError::ParentRejected);
            }
        }
        let left_at = match &beside {
            Some(_) => MaskVector::ZERO,
            None => {
                let sights = self.sights_of(clip, knowledge);
                known.line_shift(&known.evaluated_style_at(seen_at), seen_at, &sights)
            }
        };
        let clip = self.editable_clip_mut(clip)?;
        clip.beside = beside;
        clip.shift_place(left_at);
        Ok(EditOutcome::Changed)
    }

    /// Выстраивает клипы по порядку, в котором они уже стоят, с одинаковым просветом: средним из тех, что
    /// между ними сейчас. Первый остаётся на месте.
    pub(crate) fn line_up(
        &mut self,
        clips: &[ClipId],
        way: LineUp,
        at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        /// Клип ряда: где его видят соседи и чем он равняется на них сам.
        struct Placed {
            id: ClipId,
            shown: LaidArea,
            own: LaidArea,
        }
        let mut placed: Vec<Placed> = Vec::new();
        for id in clips {
            // Прежние связи не в счёт: важно, где клип видят сейчас.
            let clip = self.clip(*id).ok_or(ClipOpError::ClipNotFound)?;
            let sights = self.sights_of(*id, knowledge);
            let places = clip
                .area_in_line(at, &sights)
                .zip(clip.own_place_in_line(at, &sights));
            let (shown, own) = places.ok_or(ClipOpError::ParentRejected)?;
            placed.push(Placed {
                id: *id,
                shown,
                own,
            });
        }
        if placed.len() < 2 {
            return Err(ClipOpError::ParentRejected);
        }
        placed.sort_by(|one, other| {
            let (one, other) = (way.along(one.shown.center), way.along(other.shown.center));
            one.total_cmp(&other)
        });
        let pairs = placed.windows(2);
        let gaps = pairs.map(|pair| way.side().gap_between(&pair[0].shown, &pair[1].own));
        // Клипы, лежавшие друг на друге, встают вплотную, а не внахлёст.
        let gap = (gaps.sum::<f32>() / (placed.len() - 1) as f32).round();
        let gap = gap.clamp(0.0, GAP_LIMIT);
        let mut outcome = EditOutcome::Unchanged;
        // Старые связи внутри набора могли идти в обратную сторону: сначала все отпускают.
        for Placed { id, .. } in &placed {
            outcome = outcome.or(self.set_clip_beside(*id, None, at, knowledge)?);
        }
        for pair in placed.windows(2) {
            let beside = Beside {
                pieces: vec![pair[0].id],
                side: way.side(),
                gap,
            };
            outcome = outcome.or(self.set_clip_beside(pair[1].id, Some(beside), at, knowledge)?);
        }
        Ok(outcome)
    }

    /// Клипы вот-вот уйдут из монтажа. Тот, кто стоял за ушедшим, встаёт за тем, кто был перед ним, а если
    /// перед ним никого не было — остаётся, где стоял в своём первом кадре.
    pub(super) fn close_lines_without(&mut self, leaving: &[ClipId], knowledge: &Knowledge) {
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        let orphans: Vec<(ClipId, Beside, Time)> = clips
            .filter(|clip| !leaving.contains(&clip.id()))
            .filter_map(|clip| Some((clip.id(), clip.beside()?.clone(), clip.start())))
            .filter(|(_, own, _)| own.pieces.iter().all(|piece| leaving.contains(piece)))
            .collect();
        for (orphan, own, start) in orphans {
            let ahead = self.first_staying(&own, leaving);
            let sights = self.sights_of(orphan, knowledge);
            let Some(clip) = self.clip_mut(orphan) else {
                continue;
            };
            if ahead.is_none() {
                let by = clip.line_shift(&clip.evaluated_style_at(start), start, &sights);
                clip.shift_place(by);
            }
            clip.beside = ahead.map(|pieces| Beside { pieces, ..own });
        }
    }

    /// Ближайший впереди в том же ряду, кто остаётся.
    fn first_staying(&self, own: &Beside, leaving: &[ClipId]) -> Option<Vec<ClipId>> {
        let mut next = own.clone();
        // Кругов в рядах не бывает, но счёт всё равно ограничен числом уходящих.
        for _ in leaving {
            let gone = next.pieces.first()?;
            next = self.clip(*gone)?.beside()?.clone();
            if next.side != own.side {
                return None;
            }
            if !next.pieces.iter().all(|piece| leaving.contains(piece)) {
                return Some(next.pieces);
            }
        }
        None
    }

    /// Каким станет просвет, если клип в ряду переставить так, как в `style`: ближний к соседу край идёт за
    /// рукой. `None` — клип не в ряду или его место не меняли.
    pub(super) fn gap_after(
        &self,
        clip: ClipId,
        style: &ClipStyle,
        knowledge: &Knowledge,
    ) -> Option<f32> {
        let known = self.clip(clip)?;
        let beside = known.beside()?;
        let is_moved = [style.pos_x, style.pos_y] != [known.style.pos_x, known.style.pos_y];
        if !is_moved {
            return None;
        }
        let sights = self.sights_of(clip, knowledge);
        // Сосед на месте, поэтому считать можно от любой точки.
        let anywhere = LaidArea {
            center: MaskVector::ZERO,
            size: MaskVector::ZERO,
        };
        let gap_with = |style| {
            let area = known.area_with(style, known.start(), &sights)?;
            Some(beside.side.gap_between(&anywhere, &area))
        };
        let by = gap_with(style)? - gap_with(&known.style)?;
        Some((beside.gap + by).clamp(-GAP_LIMIT, GAP_LIMIT))
    }

    /// Соседа разрезали: клип стоит за обеими половинами, за каждой в своё время.
    pub(super) fn share_beside(&mut self, left: ClipId, right: ClipId) {
        for clip in self.clips_where(|clip| clip.beside.is_some()) {
            if let Some(beside) = &mut clip.beside
                && beside.pieces.contains(&left)
            {
                beside.pieces.push(right);
            }
        }
    }

    /// Забывает соседей, которых больше нет, и разрывает круги: в файле бывает что угодно.
    pub(super) fn drop_lost_neighbours(&mut self) {
        let clips = || self.tracks().iter().flat_map(|track| track.clips());
        // Это идёт после каждой правки, а рядов в проекте обычно нет.
        if clips().all(|clip| clip.beside.is_none()) {
            return;
        }
        let known: HashSet<ClipId> = clips()
            .filter(|clip| clip.has_drawn_size())
            .map(Clip::id)
            .collect();
        let has_lost = |clip: &Clip| {
            let beside = clip.beside.as_ref();
            beside.is_some_and(|beside| has_lost_pieces(&beside.pieces, &known))
        };
        for clip in self.clips_where(has_lost) {
            if let Some(beside) = &mut clip.beside {
                beside.pieces.retain(|piece| known.contains(piece));
                if beside.pieces.is_empty() {
                    clip.beside = None;
                }
            }
        }
        self.untie_rows_in_circles();
    }

    /// Круг рвёт тот клип, до которого дошли первым. Остальным после этого ждать уже некого, поэтому круги каждый раз ищут заново.
    fn untie_rows_in_circles(&mut self) {
        loop {
            let knots = self.waiting_for_themselves();
            let clips = self.tracks().iter().flat_map(|track| track.clips());
            let mut rows = clips.filter(|clip| clip.has_drawn_size() && clip.beside.is_some());
            let circled = rows.find(|clip| knots.contains((Aspect::Place, clip.id())));
            let Some(circled) = circled.map(Clip::id) else {
                return;
            };
            if let Some(clip) = self.clip_mut(circled) {
                clip.beside = None;
            }
        }
    }
}

#[cfg(test)]
#[path = "beside_tests.rs"]
mod tests;
