//! Что программа сделала в открытой ветке и как это снять: одну правку или всё, начиная с неё.
use super::{ConnectionsAction, button, words};
use crate::{
    config::AppConfig,
    state::connections::{ConnectionsPage, ConnectorPast, Undoing},
    ui::settings::rows::line,
};
use egui::{Align, Label, Layout, RichText, ScrollArea, Ui};
use protocol::{ConnectorId, Reach};
use std::time::SystemTime;

/// Выше этого список прокручивается: карточка обязана остаться карточкой.
const LIST_HEIGHT: f32 = 200.0;
const SCROLL_BAR: f32 = 10.0;
/// Имя правки и серая строка под ним — одно целое.
const DETAILS_GAP: f32 = 1.0;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    connector: &ConnectorId,
    page: &mut ConnectionsPage,
    past: Option<&ConnectorPast>,
    asked: &mut Vec<ConnectionsAction>,
) {
    let theme = &config.theme;
    let open = page.undoing.as_ref();
    let open = open.filter(|own| own.connector == *connector);
    let label = if open.is_some() {
        "Hide its changes"
    } else {
        "Undo its changes…"
    };
    let problem = open.and_then(|own| own.problem.clone());
    let is_open = open.is_some();
    let past = past.filter(|past| is_open && past.connector == *connector);
    let mut is_turned = false;
    line(ui, |line| {
        is_turned = button(line, config, label);
        // Одну правку снимает и её строка.
        if let Some(past) = past
            && let [_, .., oldest] = past.edits.as_slice()
            && button(line, config, &words::undo_all(past.edits.len()))
        {
            asked.push(ConnectionsAction::Revert {
                connector: connector.clone(),
                edit: oldest.revision,
                reach: Reach::FromHereOn,
            });
        }
    });
    if is_turned {
        page.undoing = (!is_open).then(|| Undoing {
            connector: connector.clone(),
            problem: None,
        });
        return;
    }
    let Some(past) = past else {
        return;
    };
    ui.add_space(6.0);
    if let Some(problem) = problem {
        ui.colored_label(theme.conflict, problem);
        ui.add_space(4.0);
    }
    if past.edits.is_empty() {
        ui.colored_label(theme.text_secondary, words::nothing_to_undo(&past.variant));
        return;
    }
    ui.colored_label(theme.text_secondary, words::what_to_undo(&past.variant));
    let list = ScrollArea::vertical()
        .id_salt("its_changes")
        .auto_shrink([false, true])
        .max_height(LIST_HEIGHT)
        .min_scrolled_height(LIST_HEIGHT);
    let now = SystemTime::now();
    list.show(ui, |ui| {
        // Полоса прокрутки не ложится на кнопки.
        ui.set_max_width(ui.available_width() - SCROLL_BAR);
        for (number, edit) in past.edits.iter().enumerate() {
            let mut ask = |reach| {
                asked.push(ConnectionsAction::Revert {
                    connector: connector.clone(),
                    edit: edit.revision,
                    reach,
                });
            };
            ui.push_id(edit.revision.0, |ui| {
                line(ui, |line| {
                    line.with_layout(Layout::right_to_left(Align::Center), |end| {
                        // После последней правки снимать нечего.
                        if number > 0 && button(end, config, "Undo from here on") {
                            ask(Reach::FromHereOn);
                        }
                        if button(end, config, "Undo") {
                            ask(Reach::ThisEdit);
                        }
                        // Когда и что — под самим именем: иначе не понять, к какой из соседних правок это относится.
                        end.with_layout(Layout::top_down(Align::Min), |rest| {
                            rest.spacing_mut().item_spacing.y = DETAILS_GAP;
                            rest.add(Label::new(&edit.words).truncate());
                            if let Some(details) = words::details(edit, now) {
                                let details = RichText::new(details).color(theme.text_secondary);
                                rest.add(Label::new(details).truncate());
                            }
                        });
                    });
                });
            });
        }
    });
}
