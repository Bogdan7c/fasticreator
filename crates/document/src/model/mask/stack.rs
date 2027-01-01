//! Список масок одного владельца: клипа или эффекта.
use super::{Mask, MaskShape, MaskTemplate};
use crate::model::inherit::{Inherit, Way, merge_listed, pick, pick_listed};
use crate::model::weight::weighs;
use crate::model::{
    difference::DocumentObject,
    ids::{IdAllocator, MaskId},
    keyframe::KeyframeError,
    time::Time,
    wanted::{Picked, TakesOrder},
};

/// Маски в порядке действия: следующая складывается с результатом предыдущих.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MaskStack {
    masks: Vec<Mask>,
}

essence::essence! {
    struct MaskStack { masks }
}

impl Inherit for MaskStack {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        let lists = [self, then, now].map(|stack| stack.masks.as_slice());
        Self {
            masks: match way {
                Way::Look => pick_listed(lists, Mask::id, pick),
                Way::Edits => merge_listed(lists, Mask::id, pick),
            },
        }
    }
}

impl MaskStack {
    /// Берёт у `now` выбранные маски: каждую целиком.
    pub(crate) fn take(&mut self, now: &Self, order: TakesOrder, picked: Picked<'_>) {
        let whole = |own: &Mask, now: &Mask| {
            let is_taken = picked.touches(DocumentObject::Mask(own.id()));
            if is_taken { now } else { own }.clone()
        };
        let lists = [self.masks.as_slice(), now.masks.as_slice()];
        self.masks = picked.listed(lists, Mask::id, DocumentObject::Mask, order, whole);
    }

    pub(crate) const fn from_masks(masks: Vec<Mask>) -> Self {
        Self { masks }
    }

    pub fn masks(&self) -> &[Mask] {
        &self.masks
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

    /// Убирает то, что держалось за прежний файл: вырезанные предметы и движение за предметом.
    pub(in crate::model) fn forget_footage(&mut self) {
        self.masks.retain(|mask| mask.shape != MaskShape::Object);
        for mask in &mut self.masks {
            mask.follow = None;
        }
    }

    /// Копия для другого клипа: номера масок в документе не повторяются.
    /// Те же маски с номерами копии: что было в `own`, получает номер из `copy`, а остальное — новый.
    pub(crate) fn numbered_as(&self, own: &Self, copy: &Self, ids: &mut IdAllocator) -> Self {
        let mut numbered = self.clone();
        for mask in &mut numbered.masks {
            let mut pairs = own.masks.iter().zip(&copy.masks);
            let same = pairs.find(|(own, _)| own.id == mask.id);
            mask.id = same.map_or_else(|| ids.mask_like(mask.id), |(_, copy)| copy.id);
        }
        numbered
    }

    pub(crate) fn with_fresh_ids(&self, ids: &mut IdAllocator) -> Self {
        let mut copy = self.clone();
        for mask in &mut copy.masks {
            mask.id = ids.mask_like(mask.id);
        }
        copy
    }

    /// Перенимает маски общей правки. `before` — номера её масок до изменения: своя маска на том
    /// же месте — та же самая маска другого клипа, и её ключи остаются при ней.
    pub(crate) fn follow(&mut self, edited: &Self, before: &[MaskId], ids: &mut IdAllocator) {
        let mut own: Vec<_> = self.masks.drain(..).map(Some).collect();
        for mask in &edited.masks {
            let place = before.iter().position(|id| *id == mask.id);
            let same = place.and_then(|index| own.get_mut(index)?.take());
            self.masks.push(match same {
                Some(mut same) => {
                    same.take_constants_of(mask);
                    same
                }
                None => {
                    let mut added = mask.clone();
                    added.id = ids.mask_like(mask.id);
                    added.forget_animation();
                    added
                }
            });
        }
    }

    pub(crate) fn forget_animation(&mut self) {
        self.masks.iter_mut().for_each(Mask::forget_animation);
    }

    /// Едет ли хоть одна маска за предметом: тогда она меняется и без ключей.
    pub fn follows_object(&self) -> bool {
        self.masks.iter().any(|mask| mask.follow.is_some())
    }

    /// Меняются ли маски со временем: по ключам или вслед за предметом. Нет — достаточно посчитать
    /// их один раз.
    pub fn changes_over_time(&self) -> bool {
        self.follows_object()
            || self
                .masks
                .iter()
                .any(|mask| mask.keyframes.changes_over_time())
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

weighs!(MaskStack {
    heap: [masks],
    lists: [],
    plain: [],
    shared: [],
});
