//! Что можно сделать с эффектом: пункты его меню на клипе и в библиотеке.
use super::EffectLibrary;
use crate::{model::creative::EffectKind, state::effect_note::EffectAction};
use effect_catalog::Effect;

impl EffectLibrary {
    /// Меню эффекта, который стоит на клипе. Пустое — предложить нечего.
    pub fn offers_for_placed(&self, kind: &EffectKind) -> Vec<EffectAction> {
        let mut offers = Vec::new();
        if self.other_version(kind).is_some() {
            offers.extend([EffectAction::Update, EffectAction::UpdateEverywhere]);
        }
        match kind {
            EffectKind::Catalog(settings) => {
                let effect = settings.effect();
                let is_drawn = !effect.passes().is_empty();
                if is_drawn && self.effect(effect.id()).is_none() {
                    offers.push(EffectAction::SaveToLibrary);
                }
                offers.extend(Self::offers_for_shelved(effect));
            }
            // Прочитать копию нельзя, но посмотреть и отдать другим можно.
            EffectKind::Unknown(effect) if effect.copy.is_some() => {
                offers.extend([EffectAction::ViewSource, EffectAction::Export]);
            }
            EffectKind::Unknown(_) | EffectKind::Lut(_) => {}
        }
        offers
    }

    /// Меню эффекта в библиотеке. Звук считает сама программа: кода у него нет.
    pub fn offers_for_shelved(effect: &Effect) -> Vec<EffectAction> {
        if effect.passes().is_empty() {
            return Vec::new();
        }
        vec![
            EffectAction::DuplicateAndEdit,
            EffectAction::ViewSource,
            EffectAction::Export,
        ]
    }
}
