//! Преобразование вкладок приложения в независимые painter-значки.
//! UI-крейт не знает о каталогах, источниках или документе редактора.

use crate::library::LibraryTab;
pub use fasticut_ui::icons::{IconKind, IconState, draw_icon, draw_icon_state};

// Возвращаем значок для вкладки библиотеки.
pub fn for_tab(tab: LibraryTab) -> IconKind {
    // Выбираем вариант по вкладке.
    match tab {
        // Медиа рисуем папкой.
        LibraryTab::Media => IconKind::Media,
        // Аудио рисуем волной.
        LibraryTab::Audio => IconKind::Audio,
        // Текст рисуем буквой.
        LibraryTab::Text => IconKind::Text,
        // Наклейки рисуем улыбкой.
        LibraryTab::Graphics => IconKind::Stickers,
        // Эффекты рисуем искрой.
        LibraryTab::Effects => IconKind::Effects,
        LibraryTab::Transitions => IconKind::Transitions,
        LibraryTab::Subtitles => IconKind::Captions,
        LibraryTab::Filters => IconKind::Filters,
        // Настройку рисуем ползунками.
    }
}
