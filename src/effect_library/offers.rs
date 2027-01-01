//! Что можно сделать с эффектом: пункты его меню на клипе и в библиотеке.
use super::EffectLibrary;
use crate::model::creative::EffectKind;
use effect_catalog::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectAction {
    /// Повторить оборвавшуюся пробу.
    CheckAgain,
    /// Взять версию из библиотеки.
    Update,
    /// То же для всех таких эффектов проекта.
    UpdateEverywhere,
    /// Положить копию из проекта в библиотеку.
    SaveToLibrary,
    /// Сделать из него свой эффект и открыть его файлы.
    DuplicateAndEdit,
    ViewSource,
    Export,
}

impl EffectAction {
    /// Имена языка, до которых доводит действие. Пусто — оно только показывает файлы.
    pub const fn leads_to(self) -> &'static [&'static str] {
        match self {
            Self::CheckAgain => &["effect.check"],
            Self::Update => &["effect.set_code", "transition.set_kind", "motion.change"],
            Self::UpdateEverywhere => &["effect.update_everywhere"],
            Self::SaveToLibrary => &["shelf.put"],
            Self::DuplicateAndEdit => &["shelf.put", "effect.set_code", "effect.replace"],
            Self::Export => &["shelf.export"],
            Self::ViewSource => &[],
        }
    }

    /// Правит ли действие сам монтаж: на запертой дорожке такие недоступны.
    pub const fn changes_the_clip(self) -> bool {
        match self {
            // Копия встаёт на клип вместо оригинала.
            Self::Update | Self::DuplicateAndEdit => true,
            // Запертые дорожки обновление обходит само.
            Self::UpdateEverywhere
            | Self::CheckAgain
            | Self::SaveToLibrary
            | Self::ViewSource
            | Self::Export => false,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::CheckAgain => "Check again",
            Self::Update => "Update",
            Self::UpdateEverywhere => "Update everywhere",
            Self::SaveToLibrary => "Save to library",
            Self::DuplicateAndEdit => "Duplicate and edit",
            Self::ViewSource => "View source",
            Self::Export => "Export effect…",
        }
    }
}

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
