//! Меню карточки материала: способы поставить его в монтаж.

use super::LibraryAction;
use crate::config::AppConfig;
use crate::library::CardKey;
use crate::model::project::{Material, SourceEdit};
use crate::ui::editor_request::{EditorActionRequest, main_chord_of};
use crate::widgets::menu::{menu_hint_row, menu_row, menu_separator};
use egui::Response;

/// На месте ли файл материала.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceFile {
    Present,
    Missing,
}

pub(super) fn show(
    card: &Response,
    key: CardKey,
    file: SourceFile,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    // Файл, который ещё разбирается, ставить в монтаж нечем.
    let Some(material) = key.material() else {
        return;
    };
    card.context_menu(|menu| {
        for (label, edit) in [
            ("Append to timeline", SourceEdit::Append),
            ("Insert at playhead", SourceEdit::Insert),
            ("Connect above", SourceEdit::Connect),
            ("Overwrite at playhead", SourceEdit::Overwrite),
        ] {
            let hint = main_chord_of(EditorActionRequest::PlaceSource(edit)).unwrap_or_default();
            if menu_hint_row(menu, label, &hint, config).clicked() {
                actions.push(LibraryAction::PlaceSource { material, edit });
                menu.close();
            }
        }
        menu_separator(menu, config);
        match material {
            Material::Media(media) => {
                if file == SourceFile::Missing
                    && menu_row(menu, "Locate missing file…", config).clicked()
                {
                    actions.push(LibraryAction::RelinkSource { media });
                    menu.close();
                }
                if menu_row(menu, "Remove from library", config).clicked() {
                    actions.push(LibraryAction::DeleteSource { media });
                    menu.close();
                }
            }
            Material::Compound(compound) => {
                if menu_row(menu, "Open compound clip", config).clicked() {
                    actions.push(LibraryAction::OpenCompound { compound });
                    menu.close();
                }
                if menu_row(menu, "Remove from library", config).clicked() {
                    actions.push(LibraryAction::DeleteCompound { compound });
                    menu.close();
                }
            }
        }
    });
}
