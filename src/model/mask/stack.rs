//! Список масок одного владельца: клипа или эффекта.
use super::{Mask, MaskTemplate};
use crate::model::{
    ids::{IdAllocator, MaskId},
    keyframe::KeyframeError,
    time::Time,
};

/// Маски в порядке действия: следующая складывается с результатом предыдущих.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MaskStack {
    masks: Vec<Mask>,
}

impl MaskStack {
    pub(crate) const fn from_masks(masks: Vec<Mask>) -> Self {
        Self { masks }
    }

    pub fn masks(&self) -> &[Mask] {
        &self.masks
    }

    pub fn is_empty(&self) -> bool {
        self.masks.is_empty()
    }

    pub fn mask(&self, id: MaskId) -> Option<&Mask> {
        self.masks.iter().find(|mask| mask.id == id)
    }

    pub(crate) fn mask_mut(&mut self, id: MaskId) -> Option<&mut Mask> {
        self.masks.iter_mut().find(|mask| mask.id == id)
    }

    pub(crate) fn add(&mut self, id: MaskId, template: MaskTemplate) {
        self.masks.push(Mask::new(id, template));
    }

    /// Отвечает, была ли такая маска.
    pub(crate) fn remove(&mut self, id: MaskId) -> bool {
        let before = self.masks.len();
        self.masks.retain(|mask| mask.id != id);
        self.masks.len() < before
    }

    /// Копия для другого клипа: номера масок в документе не повторяются.
    pub(crate) fn with_fresh_ids(&self, ids: &mut IdAllocator) -> Self {
        let mut copy = self.clone();
        for mask in &mut copy.masks {
            mask.id = ids.mask();
        }
        copy
    }

    pub fn is_animated(&self) -> bool {
        self.masks.iter().any(|mask| mask.keyframes.is_animated())
    }

    /// Правит анимацию каждой маски: клип изменил свой отрезок или длину.
    pub(crate) fn change_animation(&mut self, change: impl FnMut(&mut Mask)) {
        self.masks.iter_mut().for_each(change);
    }

    pub(crate) fn validate_duration(&self, duration: Time) -> Result<(), KeyframeError> {
        let mut masks = self.masks.iter();
        masks.try_for_each(|mask| mask.keyframes.validate_duration(duration))
    }
}
