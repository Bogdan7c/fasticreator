//! Кто подключён через коннектор прямо сейчас и что владелец решил о каждом отдельно.
use super::{ConnectionsAction, button, words};
use crate::{
    config::AppConfig,
    session::door::{ClientView, ConnectorView, DoorAction},
    state::connections::ConnectionsPage,
    theme::fonts,
    ui::settings::rows::{hint, line, row},
};
use egui::{ComboBox, Ui};
use protocol::{ClientRule, Right};

const RULE_WIDTH: f32 = 180.0;

/// Имя программа сказала сама, поэтому оно второстепенно.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    page: &mut ConnectionsPage,
    asked: &mut Vec<ConnectionsAction>,
) {
    for client in &view.clients {
        ui.push_id(client.id.0, |ui| one(ui, config, view, client, page, asked));
    }
    if !view.newcomers.is_empty() {
        line(ui, |line| {
            line.colored_label(config.theme.text_secondary, words::NEWCOMERS_LIMITED);
            if button(line, config, words::LIFT_NEWCOMERS) {
                let connector = view.connector.id.clone();
                asked.push(ConnectionsAction::Ask(DoorAction::LiftNewcomers(connector)));
            }
        });
    }
}

fn one(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    client: &ClientView,
    page: &mut ConnectionsPage,
    asked: &mut Vec<ConnectionsAction>,
) {
    let is_open = page.limited == Some(client.id);
    row(ui, config, "Connected now", |line| {
        if button(line, config, "Disconnect") {
            asked.push(ConnectionsAction::Ask(DoorAction::Expel(client.id)));
        }
        let label = if is_open { "Done limiting" } else { "Limit…" };
        if button(line, config, label) {
            page.limited = (!is_open).then_some(client.id);
        }
        let from = client.page.as_deref();
        let from = from.map(|page| format!(" · {page}")).unwrap_or_default();
        let name = format!("calls itself “{}”{from}", client.name.as_str());
        line.colored_label(config.theme.text_secondary, name);
    });
    for ruled in &client.rules {
        let program = view.standing.iter().find(|own| own.right == ruled.right);
        hint(ui, config, &words::ruled(ruled.right, ruled.rule, program));
    }
    if !is_open {
        return;
    }
    for (group, rights) in words::GROUPS {
        ui.label(fonts::strong(group, 12.0, config.theme.text_secondary));
        for right in rights {
            if let Some(rule) = rule_picker(ui, config, client, *right) {
                asked.push(ConnectionsAction::Ask(DoorAction::SetClientRule {
                    client: client.id,
                    right: *right,
                    rule,
                }));
            }
        }
    }
}

fn rule_picker(
    ui: &mut Ui,
    config: &AppConfig,
    client: &ClientView,
    right: Right,
) -> Option<ClientRule> {
    let known = client.rules.iter().find(|own| own.right == right);
    let known = known.map_or(ClientRule::AsConnector, |own| own.rule);
    let mut wanted = known;
    ui.push_id(right, |ui| {
        row(ui, config, words::title(right), |knob| {
            let list = ComboBox::from_id_salt("client_rule")
                .selected_text(words::rule(known))
                .width(RULE_WIDTH);
            list.show_ui(knob, |list| {
                for rule in [
                    ClientRule::AsConnector,
                    ClientRule::Ask,
                    ClientRule::Deny,
                    ClientRule::AllowWhileHere,
                ] {
                    list.selectable_value(&mut wanted, rule, words::rule(rule));
                }
            });
        });
    });
    (wanted != known).then_some(wanted)
}
