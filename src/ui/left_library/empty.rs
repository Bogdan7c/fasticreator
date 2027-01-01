//! Пустая Media-библиотека: первичное действие и честное объяснение возможностей.

use super::LibraryAction;
use crate::config::AppConfig;
use crate::ui::notices;
use crate::widgets::control::Availability;
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::import_tile::{ImportTileWords, import_tile};
use egui::{ScrollArea, Ui};

/// Возвращаем тот же typed import intent, который использует populated-library toolbar.
pub(super) fn show(
    ui: &mut Ui,
    availability: Availability,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    // Высота принадлежит панели; прокрутка сохраняет доступ к пояснениям при UI zoom 150%.
    ScrollArea::vertical()
        .id_salt("empty_media_library")
        // Иначе в низком окне список распирает панель, и она заезжает на таймлайн.
        .min_scrolled_height(0.0)
        .auto_shrink([false, false])
        .show(ui, |content| {
            let words = ImportTileWords {
                title: notices::LIBRARY_IMPORT_LABEL,
                hint: notices::LIBRARY_IMPORT_HINT,
            };
            if import_tile(content, words, availability, config)
                .leads_to(LibraryAction::ImportFiles.leads_to())
                .clicked()
            {
                actions.push(LibraryAction::ImportFiles);
            }
            content.add_space(config.widget_layout.content_gap);
            content.colored_label(config.theme.text_secondary, notices::LIBRARY_EMPTY);
            content.add_space(config.widget_layout.content_gap);
            content.colored_label(
                config.theme.text_secondary,
                notices::LIBRARY_EMPTY_CAPABILITIES,
            );
        });
}
