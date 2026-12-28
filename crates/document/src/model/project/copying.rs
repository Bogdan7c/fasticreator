//! Копии клипа и фигура, вдоль которой они стоят: включить, выключить и поставить постоянные значения.
use super::{Clip, ClipOpError, ClipSights, EditOutcome, Project};
use crate::model::{
    clip_style::ClipStyle,
    copies::{Copies, CopiesKnob, ZoneNumber},
    ids::ClipId,
    keyframe::{KeyframeError, KeyframeParameter, StyleParameter},
    knowledge::Knowledge,
    mask::MaskVector,
    ruler,
    time::Time,
};
use effect_catalog::KnobValues;
use property::KnobValue;

impl Clip {
    /// Копии клипа. `None` — он один.
    pub fn copies(&self) -> Option<&Copies> {
        self.copies.as_ref()
    }

    /// Есть ли у клипа картинка, которую можно повторить.
    pub fn can_be_copied(&self) -> bool {
        self.has_picture()
    }

    pub(super) fn copies_mut(&mut self) -> Option<&mut Copies> {
        self.copies.as_mut()
    }

    pub(super) fn keyed_copies(&mut self) -> Result<&mut Copies, KeyframeError> {
        self.copies_mut().ok_or(KeyframeError::ParameterNotAnimated)
    }
}

/// Чужая фигура, по которой стоят копии, в один момент.
pub struct CopiesGuide<'a> {
    pub clip: &'a Clip,
    pub sights: &'a ClipSights,
    /// Момент монтажа, в который на неё смотрят: за краями своего клипа она стоит.
    pub moment: Time,
    /// Где она на экране.
    pub style: ClipStyle,
    /// Кадр, в котором отсчитано место клипа с копиями: группа и предмет, которые его везут. Собственные
    /// место, поворот и движения клипа сюда не входят: они двигают уже готовую стену.
    pub ride: ClipStyle,
}

impl Clip {
    /// Фигура, по которой стоят копии. `None` — её не выбрали или она ждёт самого этого клипа.
    pub fn copies_guide_at<'a>(&self, at: Time, sights: &'a ClipSights) -> Option<CopiesGuide<'a>> {
        let guide = sights.guide.as_ref()?.piece_at(at)?;
        let last = Time::from_ticks(guide.clip.end().ticks() - 1);
        let moment = at.clamp(guide.clip.start(), last);
        Some(CopiesGuide {
            clip: &guide.clip,
            sights: &guide.sights,
            moment,
            style: guide.clip.shown_style_at(moment, &guide.sights),
            ride: self.ride_at(at, sights),
        })
    }

    /// Кладёт стену ровно на фигуру с серединой `center`: сдвиг клипа убирает, а его размер и поворот отдаёт
    /// копиям вместе с расстояниями между ними. Дальше Transform двигает стену целиком, вокруг середины фигуры. То, что уже движется
    /// по ключам или за другой ручкой, остаётся как есть.
    fn settle_on_guide(&mut self, center: MaskVector) {
        use StyleParameter::{Rotation, Scale};
        let moves = |parameter: KeyframeParameter| self.moves(parameter);
        let stands = !moves(KeyframeParameter::Position);
        let is_plain = |knob: CopiesKnob| !moves(KeyframeParameter::Copies(knob.id()));
        let gives_size = self.style.uniform_scale
            && !moves(Scale.into())
            && CopiesKnob::LENGTHS.into_iter().all(is_plain);
        let gives_turn = !moves(Rotation.into()) && is_plain(CopiesKnob::EachTurn);
        let old = self.style.clone();
        if stands {
            self.style.pivot = center;
            self.style.put_pivot(center);
        }
        let (size, turn) = (self.style.scale_x(), self.style.rotation);
        if gives_size {
            self.style.set_scale_axes(100.0, 100.0);
        }
        if gives_turn {
            self.style.rotation = 0.0;
        }
        let now = self.style.clone();
        let Some(copies) = self.copies_mut() else {
            return;
        };
        // На экране зоны остаются там же.
        copies.move_zones(|place| now.untouched(old.on_frame(place)));
        if gives_size {
            copies.grow(size / 100.0);
        }
        if gives_turn {
            let own = copies.number_at(CopiesKnob::EachTurn, Time::ZERO);
            let turn = KnobValue::Number(own + turn);
            copies.set_constant(CopiesKnob::EachTurn.id(), &turn);
        }
    }

    /// Стена уходит с фигуры и встаёт там же, но вокруг своей середины `center`.
    fn leave_guide(&mut self, center: MaskVector) {
        if self.moves(KeyframeParameter::Position) {
            return;
        }
        let old = self.style.clone();
        self.style.pivot = center;
        self.style.put_pivot(old.pivot_place());
        let now = self.style.clone();
        if let Some(copies) = self.copies_mut() {
            copies.move_zones(|place| now.untouched(old.on_frame(place)));
        }
    }

    /// Клип скопировали вместе с фигурой: копия стоит по копии.
    pub(super) fn move_guide(&mut self, copy_of: impl Fn(ClipId) -> Option<ClipId>) {
        self.change_guide(|pieces| {
            let copies: Vec<ClipId> = pieces.iter().copied().filter_map(&copy_of).collect();
            if !copies.is_empty() {
                *pieces = copies;
            }
        });
    }

    /// Фигуру разрезали: каждая половина ведёт копии в своё время.
    pub(super) fn share_guide(&mut self, left: ClipId, right: ClipId) {
        self.change_guide(|pieces| {
            if pieces.contains(&left) {
                pieces.push(right);
            }
        });
    }

    pub(super) fn drop_lost_guide(&mut self, is_known: impl Fn(&ClipId) -> bool) {
        self.change_guide(|pieces| pieces.retain(&is_known));
    }

    /// Чужие клипы, на которые смотрят копии, частицы и физика.
    fn change_guide(&mut self, change: impl Fn(&mut Vec<ClipId>)) {
        if let Some(copies) = self.copies_mut() {
            change(copies.guide_mut());
        }
        if let Some(simulation) = self.simulation_mut() {
            simulation.change_clips(&change);
        }
        if let Some(physics) = self.physics_mut() {
            physics.change_clips(&change);
        }
        if let Some(performance) = self.performance_mut() {
            performance.change_clips(&change);
        }
    }
}

impl Project {
    /// Фигуры, вдоль которых или внутри которых могут встать копии: видны с клипом в одно время. Ближние по
    /// дорожкам — первыми, а размноженные сами — последними: их редко берут направляющей. Выключенная
    /// фигура тоже годится: так её не видно в кадре, а копии стоят.
    pub fn guides_for(&self, clip: ClipId) -> Vec<&Clip> {
        let tracks = || self.tracks().iter().enumerate();
        let own = tracks().find_map(|(height, track)| Some((height, track.clip(clip)?)));
        let Some((height, own)) = own else {
            return Vec::new();
        };
        let mut found: Vec<(usize, &Clip)> = tracks()
            .flat_map(|(track, clips)| clips.clips().iter().map(move |clip| (track, clip)))
            .filter(|(_, other)| other.id() != clip && other.shape().is_some())
            .filter(|(_, other)| other.start() < own.end() && own.start() < other.end())
            .collect();
        found.sort_by_key(|(track, other)| (other.copies().is_some(), track.abs_diff(height)));
        found.into_iter().map(|(_, clip)| clip).collect()
    }

    /// Середина клипа `of` в кадре, где отсчитано место клипа `clip`.
    fn center_beside(&self, of: ClipId, clip: ClipId, knowledge: &Knowledge) -> MaskVector {
        let place = || {
            let (of, clip) = (self.clip(of)?, self.clip(clip)?);
            let sights = self.sights_of(of.id(), knowledge);
            let at = of.start().max(clip.start());
            let area = ruler::drawn_area(of, at, &sights)?;
            let shown = of.shown_style_at(at, &sights).on_frame(area.center);
            let ride = clip.ride_at(at, &self.sights_of(clip.id(), knowledge));
            Some(ride.untouched(shown)).filter(|place| place.is_finite())
        };
        // Мерить нечего: стена вертится вокруг середины кадра.
        place().unwrap_or(MaskVector::ZERO)
    }

    /// Ставит копии по фигуре другого клипа, ровно на неё.
    pub(crate) fn set_copies_guide(
        &mut self,
        clip: ClipId,
        guide: ClipId,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let is_shape = self.clip(guide).is_some_and(|clip| clip.shape().is_some());
        if guide == clip || !is_shape {
            return Err(ClipOpError::GuideRejected);
        }
        let center = self.center_beside(guide, clip, knowledge);
        let clip = self.editable_clip_mut(clip)?;
        let before = clip.clone();
        let copies = clip.copies_mut().ok_or(ClipOpError::CopiesRejected)?;
        // Разрезанная фигура остаётся всеми своими кусками.
        if !copies.guide().contains(&guide) {
            *copies.guide_mut() = vec![guide];
        }
        clip.settle_on_guide(center);
        Ok(EditOutcome::of(*clip != before))
    }

    /// Включает копии с такими ручками или выключает их вместе с ключами.
    pub(crate) fn set_clip_copies(
        &mut self,
        clip: ClipId,
        copies: Option<Copies>,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        if copies.is_some() && !clip.can_be_copied() {
            return Err(ClipOpError::CopiesRejected);
        }
        let is_new = clip.copies != copies;
        clip.copies = copies;
        Ok(EditOutcome::of(is_new))
    }

    pub(crate) fn add_copies_zone(
        &mut self,
        clip: ClipId,
        place: MaskVector,
        radius: f32,
    ) -> Result<ZoneNumber, ClipOpError> {
        let zone = self.ids.zone();
        let clip = self.editable_clip_mut(clip)?;
        let copies = clip.copies_mut().ok_or(ClipOpError::CopiesRejected)?;
        copies
            .add_zone(zone, place, radius)
            .ok_or(ClipOpError::TooManyZones)
    }

    pub(crate) fn remove_copies_zone(
        &mut self,
        clip: ClipId,
        zone: ZoneNumber,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        let copies = clip.copies_mut().ok_or(ClipOpError::CopiesRejected)?;
        Ok(EditOutcome::of(copies.remove_zone(zone)))
    }

    /// Новые постоянные значения ручек копий.
    pub(crate) fn set_copies_values(
        &mut self,
        clip: ClipId,
        values: &KnobValues,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let own_center = self.clip(clip).and_then(|clip| {
            ruler::drawn_area(clip, clip.start(), &self.sights_of(clip.id(), knowledge))
        });
        let own_center = own_center.map_or(MaskVector::ZERO, |area| area.center);
        self.edit_animation(clip, |clip| {
            let copies = clip.keyed_copies()?;
            let follows = |copies: &Copies| {
                !copies.guide().is_empty() && copies.arrange_at(Time::ZERO).needs_guide()
            };
            let was_following = follows(copies);
            for (key, value) in values {
                copies.set_constant(*key, value);
            }
            if was_following && !follows(copies) {
                clip.leave_guide(own_center);
            }
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "copying_tests.rs"]
mod tests;
