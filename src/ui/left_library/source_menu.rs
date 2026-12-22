//! Меню карточки материала: способы поставить его в монтаж.

use super::LibraryAction;
use crate::config::AppConfig;
use crate::library::CardKey;
use crate::model::project::SourceEdit;
use crate::ui::editor_request::{EditorActionRequest, main_chord_of};
use crate::widgets::menu::{menu_frame, menu_hint_row, menu_row, menu_separator};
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
    let CardKey::Source(media) = key else {
        return;
    };
    card.context_menu(|menu| {
        menu_frame(config).show(menu, |menu| {
            for (label, edit) in [
                ("Append to timeline", SourceEdit::Append),
                ("Insert at playhead", SourceEdit::Insert),
                ("Connect above", SourceEdit::Connect),
                ("Overwrite at playhead", SourceEdit::Overwrite),
            ] {
                let hint =
                    main_chord_of(EditorActionRequest::PlaceSource(edit)).unwrap_or_default();
                if menu_hint_row(menu, label, &hint, config).clicked() {
                    actions.push(LibraryAction::PlaceSource { media, edit });
                    menu.close();
                }
            }
            menu_separator(menu, config);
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
        });
    });
}
