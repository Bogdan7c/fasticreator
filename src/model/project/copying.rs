//! Копии клипа и фигура, вдоль которой они стоят: включить, выключить и поставить постоянные значения.
use super::{Clip, ClipOpError, ClipSights, EditOutcome, Project};
use crate::model::{
    clip_style::ClipStyle, copies::Copies, ids::ClipId, keyframe::KeyframeError, time::Time,
};
use effect_catalog::KnobValues;

impl Clip {
    /// Копии клипа. `None` — он один.
    pub const fn copies(&self) -> Option<&Copies> {
        self.copies.as_ref()
    }

    /// Есть ли у клипа картинка, которую можно повторить.
    pub fn can_be_copied(&self) -> bool {
        self.has_picture()
    }

    pub(super) const fn copies_mut(&mut self) -> Option<&mut Copies> {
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
    /// Где она на экране и где сам клип с копиями.
    pub style: ClipStyle,
    pub own_style: ClipStyle,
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
            own_style: self.shown_style_at(at, sights),
        })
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

    fn change_guide(&mut self, change: impl FnOnce(&mut Vec<ClipId>)) {
        if let Some(copies) = self.copies_mut() {
            change(copies.guide_mut());
        }
    }
}

impl Project {
    /// Фигуры, вдоль которых или внутри которых могут встать копии: видны с клипом в одно время. Ближние по
    /// дорожкам — первыми. Выключенная фигура тоже годится: так её не видно в кадре, а копии стоят.
    pub fn guides_for(&self, clip: ClipId) -> Vec<&Clip> {
        let tracks = || self.tracks.iter().enumerate();
        let own = tracks().find_map(|(height, track)| Some((height, track.clip(clip)?)));
        let Some((height, own)) = own else {
            return Vec::new();
        };
        let mut found: Vec<(usize, &Clip)> = tracks()
            .flat_map(|(track, clips)| clips.clips().iter().map(move |clip| (track, clip)))
            .filter(|(_, other)| other.id() != clip && other.shape().is_some())
            .filter(|(_, other)| other.start() < own.end() && own.start() < other.end())
            .collect();
        found.sort_by_key(|(track, _)| track.abs_diff(height));
        found.into_iter().map(|(_, clip)| clip).collect()
    }

    /// Ставит копии по фигуре другого клипа.
    pub fn set_copies_guide(
        &mut self,
        clip: ClipId,
        guide: ClipId,
    ) -> Result<EditOutcome, ClipOpError> {
        let is_shape = self.clip(guide).is_some_and(|clip| clip.shape().is_some());
        if guide == clip || !is_shape {
            return Err(ClipOpError::GuideRejected);
        }
        let clip = self.editable_clip_mut(clip)?;
        let copies = clip.copies_mut().ok_or(ClipOpError::CopiesRejected)?;
        if copies.guide().contains(&guide) {
            return Ok(EditOutcome::Unchanged);
        }
        *copies.guide_mut() = vec![guide];
        Ok(EditOutcome::Changed)
    }

    /// Включает копии с такими ручками или выключает их вместе с ключами.
    pub fn set_clip_copies(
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

    /// Новые постоянные значения ручек копий.
    pub fn set_copies_values(
        &mut self,
        clip: ClipId,
        values: &KnobValues,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            let copies = clip.keyed_copies()?;
            for (key, value) in values {
                copies.set_constant(*key, value);
            }
            Ok(())
        })
    }
}
