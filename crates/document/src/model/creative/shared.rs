//! Правка, общая для нескольких клипов.
//!
//! У каждого клипа своя копия, а общие у них настройки, маски, имя и включённость. Место в списке,
//! папка и ключи — личное дело клипа: длина у клипов разная, и одна анимация на всех не ляжет.
use super::{EffectInstance, EffectKeyframes, EffectStack};
use crate::model::ids::{EffectId, IdAllocator, MaskId, ShareId};

/// На какие клипы правка ложится сама.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShareScope {
    /// Только на те, что выбрал пользователь.
    Clips,
    /// На все клипы одного файла, в том числе на будущие.
    Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SharedEffect {
    pub id: ShareId,
    pub scope: ShareScope,
}

impl EffectInstance {
    /// С кем правка общая. `None` — она принадлежит одному клипу.
    pub const fn shared(&self) -> Option<SharedEffect> {
        self.shared
    }

    /// Та же отметка для правки, собранной из файла.
    #[must_use]
    pub(crate) const fn sharing(mut self, shared: Option<SharedEffect>) -> Self {
        self.shared = shared;
        self
    }

    /// Копия той же правки для другого клипа.
    pub(crate) fn copy_for_sharing(&self, ids: &mut IdAllocator) -> Self {
        let mut copy = self.clone();
        copy.id = ids.effect_like(self.id);
        copy.masks = self.masks.with_fresh_ids(ids);
        copy.folder = None;
        copy
    }

    /// Оставляет одни постоянные значения.
    pub(crate) fn forget_animation(&mut self) {
        self.keyframes = EffectKeyframes::default();
        self.masks.forget_animation();
    }

    /// Перенимает общее у `edited`. `masks_before` — какие маски были у неё до правки: по ним
    /// видно, какой своей маске соответствует каждая.
    pub(super) fn follow(&mut self, edited: &Self, masks_before: &[MaskId], ids: &mut IdAllocator) {
        self.kind = edited.kind.clone();
        self.enabled = edited.enabled;
        self.name = edited.name.clone();
        self.masks.follow(&edited.masks, masks_before, ids);
    }
}

impl EffectStack {
    /// Копия общей правки в этом стеке.
    pub fn sharing(&self, id: ShareId) -> Option<&EffectInstance> {
        let mut instances = self.instances().iter();
        instances.find(|it| it.shared.is_some_and(|shared| shared.id == id))
    }

    /// Отмечает правку общей или возвращает её одному клипу. `false` — такой правки нет.
    pub(crate) fn share(&mut self, effect: EffectId, shared: Option<SharedEffect>) -> bool {
        let instance = self.instance_mut(effect);
        instance.map(|it| it.shared = shared).is_some()
    }

    /// Переносит правку общей копии. Без копии в стеке ничего не происходит.
    pub(crate) fn follow_shared(
        &mut self,
        edited: &EffectInstance,
        masks_before: &[MaskId],
        ids: &mut IdAllocator,
    ) {
        let own = edited.shared.and_then(|shared| self.sharing(shared.id));
        let Some(own) = own.map(EffectInstance::id).filter(|id| *id != edited.id) else {
            return;
        };
        if let Some(own) = self.instance_mut(own) {
            own.follow(edited, masks_before, ids);
        }
    }
}
