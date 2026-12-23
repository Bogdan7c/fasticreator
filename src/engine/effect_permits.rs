//! Какие эффекты можно рисовать и сколько они стоят.
//!
//! Встроенные эффекты проверены заранее. Любой другой рисуется, только если прошёл пробу
//! (`effect_trial`): код из чужой папки или из чужого проекта может надолго занять видеокарту.
use effect_catalog::{Effect, Fingerprint, built_in};
use media_engine::effect_cost::EffectCost;
use std::{collections::HashMap, sync::Arc};

/// Снимок разрешений. Копия дешёвая: она уходит в таймлайн проигрывателя.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct EffectPermits(Arc<HashMap<Fingerprint, EffectCost>>);

impl EffectPermits {
    pub(crate) fn allow(&mut self, effect: Fingerprint, cost: EffectCost) {
        Arc::make_mut(&mut self.0).insert(effect, cost);
    }

    /// `None`: эффект ещё не проверен или проверку не прошёл, и рисовать его нельзя.
    pub(crate) fn cost(&self, effect: &Effect) -> Option<EffectCost> {
        if !needs_trial(effect) {
            return Some(EffectCost::BUILT_IN);
        }
        self.0.get(&effect.fingerprint()).copied()
    }
}

/// Нужна ли эффекту проба. Имени мало: под именем встроенного мог приехать изменённый.
pub(crate) fn needs_trial(effect: &Effect) -> bool {
    let is_drawn = !effect.passes().is_empty();
    let is_ours = built_in::effect(effect.id())
        .is_some_and(|ours| ours.fingerprint() == effect.fingerprint());
    is_drawn && !is_ours
}
