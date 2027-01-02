//! Ветки проекта в окне.
//!
//! | Модуль | Что рисует |
//! | --- | --- |
//! | [`menu`] | Кнопка с именем ветки рядом с названием проекта и список под ней |
//! | [`naming`] | Вопросы: как назвать ветку и точно ли её убрать |
//! | [`panel`] | «Take changes from “…”» на месте инспектора |
//! | [`dispute`] | Карточка того, что поменяли обе ветки |
//! | [`words`] | Перемена словами |
//!
//! Меню и панель ничего не меняют: они отдают [`VariantWish`], а к ядру с ним идёт хозяин веток в [`crate::app`]. Сами они
//! держат только то, что касается вида: раскрытые строки, галочки, решения споров.
mod dispute;
pub mod menu;
pub mod naming;
pub mod panel;
pub mod words;

use crate::state::variants::Spot;
use protocol::{RemoveVariant, RenameVariant, Variant, VariantId};

/// Как зовут главную ветку: своего имени у неё нет.
pub const MAIN: &str = "Main";

/// О чём просит человек.
#[derive(Debug, Clone, PartialEq)]
pub enum VariantWish {
    Show(VariantId),
    /// Завести ветку от показанной и показать её. Без имени — придумать его.
    Make(Option<String>),
    Rename(RenameVariant),
    /// Человек уже ответил, что убрать надо: ту ветку и в той версии, о которой его спросили.
    Remove(RemoveVariant),
    /// Открыть панель с работой этой ветки.
    OpenChanges(VariantId),
    CloseChanges,
    /// Принять выбранное в панели.
    Take,
    GoTo(Spot),
}

/// Имя ветки, каким его видит человек.
/// Как ветку называют управления окна: о какой из них кнопка.
pub fn address_of(variant: VariantId) -> String {
    format!("variant:{}", variant.0)
}

pub fn name_of(variant: &Variant) -> &str {
    variant.name.as_deref().unwrap_or(MAIN)
}

/// Имя, которого ещё нет: «Variant 2» у второй ветки проекта.
pub fn free_name(variants: &[Variant]) -> String {
    let is_free = |name: &String| variants.iter().all(|own| name_of(own) != name);
    let names = (variants.len().max(1)..).map(|number| format!("Variant {number}"));
    let mut names = names.filter(is_free);
    names.next().unwrap_or_else(|| "Variant".to_owned())
}

/// «1 change», «16 changes».
pub fn changes(count: usize) -> String {
    match count {
        1 => "1 change".to_owned(),
        _ => format!("{count} changes"),
    }
}
