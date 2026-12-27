//! Булавки клипа: приколоть, вынуть и поставить постоянные значения.
use super::{Clip, ClipOpError, EditOutcome, Project};
use crate::model::{
    ids::ClipId,
    keyframe::KeyframeError,
    mask::MaskVector,
    pins::{PinNumber, Pins},
    time::Time,
};
use effect_catalog::KnobValues;

impl Clip {
    /// Булавки клипа. `None` — прикалывать нечего: своей картинки у него нет.
    pub fn pins(&self) -> Option<&Pins> {
        self.has_picture().then_some(&self.pins)
    }

    pub(super) fn pins_mut(&mut self) -> Option<&mut Pins> {
        self.has_picture().then_some(&mut self.pins)
    }

    pub(super) fn keyed_pins(&mut self) -> Result<&mut Pins, KeyframeError> {
        self.pins_mut().ok_or(KeyframeError::ParameterNotAnimated)
    }
}

impl Project {
    /// Прикалывает картинку клипа в точке `place`, какой её видно в момент `at` проекта.
    pub(crate) fn add_pin(
        &mut self,
        clip: ClipId,
        place: MaskVector,
        at: Time,
    ) -> Result<PinNumber, ClipOpError> {
        let number = self.ids.pin();
        let clip = self.editable_clip_mut(clip)?;
        let local = clip.local_time(at);
        let pins = clip.pins_mut().ok_or(ClipOpError::PinRejected)?;
        pins.add(number, place, local)
            .ok_or(ClipOpError::PinRejected)
    }

    pub(crate) fn remove_pin(
        &mut self,
        clip: ClipId,
        pin: PinNumber,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        let pins = clip.pins_mut().ok_or(ClipOpError::PinRejected)?;
        Ok(EditOutcome::of(pins.remove(pin)))
    }

    /// Вынимает все булавки: картинка снова такая, какой была.
    pub(crate) fn clear_pins(&mut self, clip: ClipId) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        let pins = clip.pins_mut().ok_or(ClipOpError::PinRejected)?;
        let before = std::mem::take(pins);
        Ok(EditOutcome::of(!before.is_empty()))
    }

    /// Новые постоянные значения ручек булавок.
    pub(crate) fn set_pin_values(
        &mut self,
        clip: ClipId,
        values: &KnobValues,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            let pins = clip.keyed_pins()?;
            for (key, value) in values {
                pins.set_constant(*key, value);
            }
            Ok(())
        })
    }
}
