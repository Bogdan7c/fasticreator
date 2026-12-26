//! Преобразование вкладок приложения в независимые painter-значки.
//! UI-крейт не знает о каталогах, источниках или документе редактора.

use crate::library::LibraryTab;
pub use fasticreator_ui::icons::{IconKind, draw_icon};

/// Значок вкладки библиотеки.
pub fn for_tab(tab: LibraryTab) -> IconKind {
    match tab {
        LibraryTab::Media => IconKind::Media,
        LibraryTab::Audio => IconKind::Audio,
        LibraryTab::Text => IconKind::Text,
        LibraryTab::Graphics => IconKind::Graphics,
        LibraryTab::Effects => IconKind::Effects,
        LibraryTab::Subtitles => IconKind::Captions,
        LibraryTab::Color => IconKind::Filters,
    }
}
