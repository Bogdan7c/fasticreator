//! Срок и папки программы. Они принадлежат коннектору, поэтому видны и при ступенях, и при роли.
use super::{ConnectionsAction, FIELD_WIDTH, HOUR, aligned, button, words, wrapped_row};
use crate::{
    config::AppConfig,
    session::door::{ConnectorView, DoorAction, Subject},
    ui::settings::rows::{hint, row},
};
use egui::{ComboBox, Ui};
use std::time::{SystemTime, UNIX_EPOCH};

/// Сколько программа работает. `until` — секунды от начала 1970 года, `None` — пока не отключат. Отдаёт выбранный срок,
/// даже если он уже показан.
pub(super) fn works(ui: &mut Ui, config: &AppConfig, until: Option<u64>) -> Option<Option<u64>> {
    let mut clicked = None;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    row(ui, config, "Works", |knob| {
        aligned(knob);
        let chosen = until.map_or_else(
            || "Until I turn it off".to_owned(),
            |until| words::left(until, now),
        );
        let list = ComboBox::from_id_salt("works_until")
            .selected_text(chosen)
            .width(FIELD_WIDTH);
        list.show_ui(knob, |list| {
            for (label, length) in [
                ("Until I turn it off", None),
                ("1 hour", Some(HOUR)),
                ("1 day", Some(24 * HOUR)),
                ("7 days", Some(7 * 24 * HOUR)),
            ] {
                if list.selectable_label(false, label).clicked() {
                    clicked = Some(length.map(|length| now + length));
                }
            }
        });
    });
    clicked
}

/// Папки программы: где ей читать и писать. Показывают именно их, а не папки отдельных строк записи, — и тогда, когда читать и писать в них сейчас нельзя: вернуть доступ может только то, что
/// человек здесь видит. Просьбу выбрать новую исполняет приложение.
pub(super) fn files(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    asked: &mut Vec<ConnectionsAction>,
) {
    row(ui, config, "Files", |knob| {
        if button(knob, config, "Add folder…") {
            asked.push(ConnectionsAction::ChooseFolder(view.connector.id.clone()));
        }
    });
    let folders = &view.connector.folders;
    if folders.is_empty() {
        hint(ui, config, words::NO_FOLDERS);
    }
    for (number, folder) in folders.iter().enumerate() {
        ui.push_id(number, |ui| {
            wrapped_row(ui, config, "", |line| {
                if button(line, config, "Remove") {
                    // Просьба называет одну эту папку: остальные, которых человек не трогал, она не вернёт и не уберёт.
                    asked.push(ConnectionsAction::Ask(DoorAction::RemoveFolder {
                        connector: view.connector.id.clone(),
                        folder: folder.clone(),
                    }));
                }
                line.colored_label(config.theme.text_secondary, folder);
                if let Some(mark) = words::removed(view, &Subject::Folder(folder.clone())) {
                    line.colored_label(config.theme.text_secondary, mark);
                    return;
                }
                // Своя у каждой папки: право, открытое в соседней, об этой ничего не говорит.
                let mark = match view.silent_folders.contains(folder) {
                    true => Some(words::FOLDER_SILENT),
                    false => view
                        .closed_folders
                        .contains(folder)
                        .then_some(words::FOLDER_OFF),
                };
                if let Some(mark) = mark {
                    line.colored_label(config.theme.text_secondary, mark);
                }
            });
        });
    }
    if !folders.is_empty() && view.silent_folders.is_empty() {
        for told in view.rulings.iter().filter_map(words::folder_unused) {
            hint(ui, config, told);
        }
    }
    if !view.silent_folders.is_empty() {
        hint(ui, config, words::SILENT_MEANS);
    }
    // Добавляемой папки в списке ещё нет: о ней говорят под списком, чтобы кнопки «Remove» не съезжали.
    if words::is_saving(
        &view.unwritten,
        |subject| matches!(subject, Subject::Folder(folder) if !folders.contains(folder)),
    ) {
        hint(ui, config, words::SAVING);
    }
    for problem in &view.problems {
        hint(
            ui,
            config,
            &format!("{} is not allowed: {}", problem.folder, problem.problem),
        );
    }
}
