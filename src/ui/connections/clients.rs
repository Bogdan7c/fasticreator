//! Кто подключён через коннектор прямо сейчас и что владелец решил о каждом отдельно.
use super::{ConnectionsAction, button, rights, words, wrapped_row};
use crate::{
    config::AppConfig,
    session::door::{ClientView, ConnectorView, DoorAction, RightChoice},
    state::connections::ConnectionsPage,
    ui::settings::rows::hint,
};
use egui::Ui;
use protocol::{ClientRule, Decision, Right};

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
        ui.horizontal_wrapped(|line| {
            line.colored_label(
                config.theme.text_secondary,
                words::newcomers(&view.newcomers),
            );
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
    wrapped_row(ui, config, "Connected now", |line| {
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
    if !is_open {
        for ruled in &client.rules {
            let program = view.standing.iter().find(|own| own.right == ruled.right);
            hint(ui, config, &words::ruled(ruled.right, ruled.rule, program));
        }
        return;
    }
    narrowing(ui, config, view, client, asked);
}

/// Урезание одного подключения: только то, что у программы есть, и то, что ему разрешено сверх неё.
fn narrowing(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    client: &ClientView,
    asked: &mut Vec<ConnectionsAction>,
) {
    let program = |right: Right| {
        let standing = view.standing.iter().find(|own| own.right == right);
        standing.map_or(Decision::Deny, |own| own.decision)
    };
    let ruled = |right: Right| {
        let own = client.rules.iter().find(|own| own.right == right);
        own.map_or(ClientRule::AsConnector, |own| own.rule)
    };
    let is_held = |right: Right| {
        program(right) != Decision::Deny || ruled(right) == ClientRule::AllowWhileHere
    };
    if !words::GROUPS
        .iter()
        .flat_map(|(_, rights)| rights.iter())
        .any(|right| is_held(*right))
    {
        hint(ui, config, words::NO_RIGHTS_TO_NARROW);
        return;
    }
    rights::groups(ui, config, is_held, |ui, right| {
        let (own, rule) = (program(right), ruled(right));
        let chosen = shown_choice(rule, own);
        let mut choices = vec![(RightChoice::Deny, "No"), (RightChoice::Allow, "Yes")];
        // Спрашивать о том, чего у программы нет, нечего: урезание не даёт права.
        if own != Decision::Deny {
            choices.insert(1, (RightChoice::Ask, "Ask"));
        }
        if let Some(choice) = rights::switch_row(ui, config, right, &choices, chosen) {
            asked.push(ConnectionsAction::Ask(DoorAction::SetClientRule {
                client: client.id,
                right,
                rule: rule_for(choice, own),
            }));
        }
        let is_newcomers_too = view
            .newcomers
            .iter()
            .any(|new| new.right == right && new.rule == rule);
        let standing = view.standing.iter().find(|own| own.right == right);
        let is_kept_out = standing.is_some_and(|own| !words::can_be_lifted(own));
        let why = match rule {
            ClientRule::AllowWhileHere if is_kept_out => Some(words::STILL_KEPT_OUT),
            ClientRule::AllowWhileHere if own == Decision::Deny => Some(words::DENIED_BUT_HERE),
            ClientRule::AllowWhileHere => Some(words::UNTIL_DISCONNECT),
            ClientRule::Deny | ClientRule::Ask if is_newcomers_too => {
                Some(words::NEW_CONNECTIONS_TOO)
            }
            _ => None,
        };
        if let Some(why) = why {
            hint(ui, config, why);
        }
    });
}

/// Что стоит на переключателе подключения: решение о нём самом, а без него — то, что выходит программе.
const fn shown_choice(rule: ClientRule, program: Decision) -> RightChoice {
    match rule {
        ClientRule::Deny => RightChoice::Deny,
        ClientRule::Ask => RightChoice::Ask,
        ClientRule::AllowWhileHere => RightChoice::Allow,
        _ => rights::choice_of(program),
    }
}

/// Выбор того же, что у программы, снимает отдельное решение. «Yes» сверх неё — разрешение до отключения.
fn rule_for(wanted: RightChoice, program: Decision) -> ClientRule {
    if wanted == rights::choice_of(program) {
        return ClientRule::AsConnector;
    }
    match wanted {
        RightChoice::Deny => ClientRule::Deny,
        RightChoice::Ask => ClientRule::Ask,
        RightChoice::Allow => ClientRule::AllowWhileHere,
        RightChoice::Usual => ClientRule::AsConnector,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Переключатель показывает ровно то решение, которое сам и поставил бы.
    #[test]
    fn a_choice_for_one_connection_reads_back_as_it_was_made() {
        use RightChoice as Choice;
        for program in [Decision::Deny, Decision::Ask, Decision::Allow] {
            for wanted in [Choice::Deny, Choice::Ask, Choice::Allow] {
                // Под запретом программы спрашивать не предлагают.
                if program == Decision::Deny && wanted == Choice::Ask {
                    continue;
                }
                let rule = rule_for(wanted, program);
                let shown = shown_choice(rule, program);
                assert_eq!(shown, wanted, "{program:?} {wanted:?} {rule:?}");
            }
        }
        assert_eq!(
            rule_for(Choice::Allow, Decision::Allow),
            ClientRule::AsConnector
        );
        assert_eq!(
            rule_for(Choice::Allow, Decision::Ask),
            ClientRule::AllowWhileHere
        );
        assert_eq!(rule_for(Choice::Deny, Decision::Allow), ClientRule::Deny);
    }
}
