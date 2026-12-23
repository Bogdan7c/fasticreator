//! Профиль цвета файла в инспекторе: чем снят материал выбранных клипов.
use super::rows::{Edits, combo_row};
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::ui::source_color::{common_color, show_choices};
use crate::widgets::control::Availability;
use egui::Ui;

/// Профиль принадлежит файлу, поэтому вместе с выбранным клипом изменятся и остальные клипы
/// этого файла. У составного клипа своего файла нет — нет и строки.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let sources = selection.source_files();
    if sources.is_empty() {
        return;
    }
    let document = selection.document();
    let shown = common_color(document, &sources).map_or("Mixed", |color| color.label());
    combo_row(ui, config, "Color profile", shown, availability, |menu| {
        if let Some(choice) = show_choices(menu, config, document, &sources) {
            edits.commands.push(EditorCommand::SetSourceColor {
                sources: choice.sources,
                color: choice.color,
            });
        }
    });
}
