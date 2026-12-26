//! Копии клипа: включить, выключить и поставить постоянные значения.
use super::{Clip, ClipOpError, EditOutcome, Project};
use crate::model::{copies::Copies, ids::ClipId, keyframe::KeyframeError};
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

impl Project {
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
