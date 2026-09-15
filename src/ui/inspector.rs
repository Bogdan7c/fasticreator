//! Контекстный инспектор свойств выбранных клипов.
//!
//! Панель получает только read-only `Project` и выделение UI. `selection_view` вычисляет
//! capabilities и mixed values, `sections` рисует только уместные контролы, а возвращённые
//! действия исполняет `EditorApp` через `EditorController`.

mod sections;
// Сохранённые text style и effect stack имеют отдельные controls и не раздувают sections.rs.
mod creative;
mod selection_view;

use eframe::egui::Ui;

use crate::config::AppConfig;
use crate::editor::EditorAction;
use crate::model::project::Project;
use crate::model::settings::FrameSize;
use crate::state::UiState;

/// Нарисовать инспектор для всего актуального selection, не выдавая панели изменяемый документ.
pub fn show(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    project: &Project,
    frame: FrameSize,
) -> Vec<EditorAction> {
    // Read-only view пересобирается на каждый кадр из ID, поэтому не держит stale ссылки.
    let selection = selection_view::InspectorSelection::from_project(project, state.selection());
    // Секции возвращают намерения, а не меняют Project во время рисования.
    sections::show(ui, config, &selection, frame, state.player.playhead)
}
