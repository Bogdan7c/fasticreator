//! Какая правка открыта у каждого клипа. Список показывает все, а ручки — только у открытой.
use crate::{
    model::{
        creative::EffectInstance,
        effects::{BuiltInEffect, EffectTarget},
        ids::{ClipId, EffectId},
        project::Clip,
    },
    state::selection::ClipSelection,
};
use std::{collections::HashMap, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChosenEffect {
    /// Коррекция, которой на клипе ещё нет: она ляжет от первого движения ручки.
    Offered,
    Placed(EffectId),
}

/// Выбор помнится у каждого клипа свой: вернувшись к клипу, правят то же самое.
#[derive(Debug, Clone, Default)]
pub struct EffectChoice {
    open: HashMap<ClipId, ChosenEffect>,
    narrowed: Option<Narrowed>,
}

/// Эффект положили на несколько клипов, а ручки открыты у одного. Действует, пока выделено ровно то же.
#[derive(Debug, Clone)]
struct Narrowed {
    clip: ClipId,
    effect: EffectId,
    /// Набор выделенных в ту минуту: любая перемена выделения делает новый, и сужение кончается само.
    selection: Arc<Vec<ClipId>>,
}

impl EffectChoice {
    pub(super) fn choose(&mut self, clip: ClipId, effect: ChosenEffect) {
        self.open.insert(clip, effect);
    }

    /// Открывает ручки эффекта `effect` у одного клипа `clip` из выделенных.
    pub(super) fn narrow(&mut self, clip: ClipId, effect: EffectId, selection: &ClipSelection) {
        let selection = selection.shared_clips();
        self.narrowed = Some(Narrowed {
            clip,
            effect,
            selection,
        });
    }

    /// Снова говорить обо всех выделенных.
    pub fn widen(&mut self) {
        self.narrowed = None;
    }

    /// Клип и эффект, которыми сужен разговор об эффектах при нынешнем выделении.
    pub fn narrowed(&self, selection: &ClipSelection) -> Option<(ClipId, EffectId)> {
        let narrowed = self.narrowed.as_ref()?;
        Arc::ptr_eq(&narrowed.selection, &selection.shared_clips())
            .then_some((narrowed.clip, narrowed.effect))
    }

    /// Открытая правка клипа. `None` — на нём нет ни одной и предложить нечего.
    pub fn of(&self, clip: &Clip) -> Option<ChosenEffect> {
        let offer = offers_correction(clip).then_some(ChosenEffect::Offered);
        let remembered = self
            .open
            .get(&clip.id())
            .copied()
            .filter(|chosen| match chosen {
                ChosenEffect::Offered => offer.is_some(),
                // Правку могли удалить или отменить.
                ChosenEffect::Placed(effect) => clip.effects().instance(*effect).is_some(),
            });
        let instances = clip.effects().instances();
        let first = || {
            let correction = instances.iter().find(|effect| is_correction(effect));
            let effect = correction.or_else(|| instances.first())?;
            Some(ChosenEffect::Placed(effect.id()))
        };
        remembered.or(offer).or_else(first)
    }
}

/// Стоит ли предложить клипу коррекцию: картинка у него есть, а коррекции ещё нет.
pub fn offers_correction(clip: &Clip) -> bool {
    let mut effects = clip.effects().instances().iter();
    clip.accepts_effects_on(EffectTarget::Picture) && !effects.any(is_correction)
}

pub fn is_correction(effect: &EffectInstance) -> bool {
    effect.kind().is(BuiltInEffect::Correction)
}
