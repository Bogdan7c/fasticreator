//! Полный список прав по группам: что выбрано, почему и с каким пределом. Виден только после явного раскрытия.
use super::{ConnectionsAction, SEGMENTS_WIDTH, words};
use crate::{
    config::AppConfig,
    session::door::{
        ConnectorView, DoorAction, RightChoice, RightStanding, RoleView, Source, counts_bytes,
        needs_folders,
    },
    theme::fonts,
    ui::settings::rows::{hint, row, wide},
    widgets::segmented::segmented,
};
use egui::{ComboBox, Ui};
use protocol::{Decision, Right};
use std::time::{SystemTime, UNIX_EPOCH};

const LIMIT_WIDTH: f32 = 150.0;
/// Из чего выбирают предел отданного. Названный в файле другой показывается как есть.
const BYTE_LIMITS: [Option<u64>; 4] = [None, Some(100 << 20), Some(1 << 30), Some(10 << 30)];

const NO_FOLDER_YET: &str = "Add a folder first: files are allowed only inside folders.";

/// Права одной программы: своё слово владельца о ней поверх роли.
pub(super) fn of_connector(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    asked: &mut Vec<ConnectionsAction>,
) {
    let has_role = view.role.is_some();
    groups(ui, config, |ui, right| {
        let standing = view.standing.iter().find(|own| own.right == right);
        let Some(standing) = standing else {
            return;
        };
        let own = view
            .connector
            .grants
            .iter()
            .find(|grant| grant.right == right);
        let chosen = match own {
            Some(grant) => choice_of(grant.decision),
            None if has_role => RightChoice::Usual,
            None => RightChoice::Deny,
        };
        let has_folders = own.is_some_and(|grant| !grant.scope.folders.is_empty());
        if let Some(choice) = picker(ui, config, right, chosen, has_role) {
            asked.push(ConnectionsAction::Ask(DoorAction::SetRight {
                connector: view.connector.id.clone(),
                right,
                choice,
            }));
        }
        explain(ui, config, standing);
        if needs_folders(right) && !has_folders && standing.decision == Decision::Deny {
            hint(ui, config, NO_FOLDER_YET);
        }
        let is_counted = own.is_some_and(|grant| grant.decision != Decision::Deny);
        if counts_bytes(right) && is_counted {
            let most = own.and_then(|grant| grant.scope.most_bytes);
            if let Some(most) = byte_limit(ui, config, most) {
                asked.push(ConnectionsAction::Ask(DoorAction::LimitBytes {
                    connector: view.connector.id.clone(),
                    right,
                    most,
                }));
            }
        }
    });
}

/// Права роли: то, что получит каждая программа, которая её носит.
pub(super) fn of_role(
    ui: &mut Ui,
    config: &AppConfig,
    view: &RoleView,
    asked: &mut Vec<ConnectionsAction>,
) {
    groups(ui, config, |ui, right| {
        let own = view.role.grants.iter().find(|grant| grant.right == right);
        let chosen = own.map_or(RightChoice::Deny, |grant| choice_of(grant.decision));
        if let Some(choice) = picker(ui, config, right, chosen, false) {
            asked.push(ConnectionsAction::Ask(DoorAction::SetRoleRight {
                role: view.role.id.clone(),
                right,
                choice,
            }));
        }
        let now = now();
        if let Some(limits) = own.and_then(|grant| words::limits(grant, now)) {
            hint(ui, config, &limits);
        }
        if let Some(reveals) = words::reveals(right) {
            hint(ui, config, reveals);
        }
        let is_counted = own.is_some_and(|grant| grant.decision != Decision::Deny);
        if counts_bytes(right) && is_counted {
            let most = own.and_then(|grant| grant.scope.most_bytes);
            if let Some(most) = byte_limit(ui, config, most) {
                asked.push(ConnectionsAction::Ask(DoorAction::LimitRoleBytes {
                    role: view.role.id.clone(),
                    right,
                    most,
                }));
            }
        }
    });
}

fn groups(ui: &mut Ui, config: &AppConfig, mut each: impl FnMut(&mut Ui, Right)) {
    for (group, rights) in words::GROUPS {
        ui.add_space(8.0);
        ui.label(fonts::strong(group, 13.0, config.theme.text_primary));
        for right in rights {
            // Подписи у переключателей всех строк одинаковы: без имени строки egui спутал бы их.
            ui.push_id(*right, |ui| each(ui, *right));
        }
    }
}

const fn choice_of(decision: Decision) -> RightChoice {
    match decision {
        Decision::Deny => RightChoice::Deny,
        Decision::Ask => RightChoice::Ask,
        Decision::Allow => RightChoice::Allow,
    }
}

/// Переключатель одной строки. Отдаёт выбор, когда его поменяли.
fn picker(
    ui: &mut Ui,
    config: &AppConfig,
    right: Right,
    chosen: RightChoice,
    has_role: bool,
) -> Option<RightChoice> {
    let mut wanted = chosen;
    row(ui, config, words::title(right), |knob| {
        wide(knob, SEGMENTS_WIDTH, |knob| {
            let mut choices = vec![
                (RightChoice::Deny, "No"),
                (RightChoice::Ask, "Ask"),
                (RightChoice::Allow, "Yes"),
            ];
            if has_role {
                choices.insert(0, (RightChoice::Usual, "Role"));
            }
            segmented(knob, &choices, &mut wanted, config);
        });
    });
    (wanted != chosen).then_some(wanted)
}

/// Итог, причина, пределы и что станет видно.
fn explain(ui: &mut Ui, config: &AppConfig, standing: &RightStanding) {
    let mut told = words::reason(standing);
    let limits = standing.grant.as_ref();
    if let Some(limits) = limits.and_then(|grant| words::limits(grant, now())) {
        told = format!("{told} · {limits}");
    }
    if let Some(reveals) = words::reveals(standing.right) {
        told = format!("{told}. {reveals}");
    }
    let color = match standing.source {
        Source::NotGiven => config.theme.text_disabled,
        _ => config.theme.text_secondary,
    };
    ui.colored_label(color, told);
}

/// Сколько всего можно отдать. `Some` — выбрали другое.
fn byte_limit(ui: &mut Ui, config: &AppConfig, most: Option<u64>) -> Option<Option<u64>> {
    let told = |most: Option<u64>| most.map_or_else(|| "No limit".to_owned(), words::size);
    let mut wanted = None;
    row(ui, config, "  Give out at most", |knob| {
        let list = ComboBox::from_id_salt("most_bytes")
            .selected_text(told(most))
            .width(LIMIT_WIDTH);
        list.show_ui(knob, |list| {
            for choice in BYTE_LIMITS {
                if list
                    .selectable_label(choice == most, told(choice))
                    .clicked()
                    && choice != most
                {
                    wanted = Some(choice);
                }
            }
        });
    });
    wanted
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
