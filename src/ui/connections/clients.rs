//! Кто подключён через коннектор прямо сейчас и что владелец решил о каждом отдельно.
use super::{ConnectionsAction, button, rights, words, wrapped_row};
use crate::{
    config::AppConfig,
    session::door::{ClientView, ConnectorView, DoorAction, RightChoice},
    state::connections::ConnectionsPage,
    ui::settings::rows::hint,
};
use egui::Ui;
use kernel::Ruling;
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
            let program = view.rulings.iter().find(|own| own.right == ruled.right);
            hint(ui, config, &words::ruled(ruled.right, ruled.rule, program));
        }
        return;
    }
    narrowing(ui, config, view, client, asked);
}

/// Урезание одного подключения: только то, что у программы есть, и то, что ему разрешено сверх неё. Что на переключателе,
/// говорит ответ ядра об этом подключении, а не решение, которое о нём записано: записанное могло ничего не дать.
fn narrowing(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    client: &ClientView,
    asked: &mut Vec<ConnectionsAction>,
) {
    let program = |right: Right| view.rulings.iter().find(|own| own.right == right);
    let ruled = |right: Right| {
        let own = client.rules.iter().find(|own| own.right == right);
        own.map_or(ClientRule::AsConnector, |own| own.rule)
    };
    let is_held = |right: Right| {
        program(right).is_some_and(|own| own.decision != Decision::Deny)
            || ruled(right) == ClientRule::AllowWhileHere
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
        let his = client.rulings.iter().find(|own| own.right == right);
        let (Some(program), Some(his)) = (program(right), his) else {
            return;
        };
        let (own, rule) = (program.decision, ruled(right));
        let mut choices = vec![(RightChoice::Deny, "No")];
        // Спрашивать о том, чего у программы нет, нечего: урезание не даёт права.
        if own != Decision::Deny {
            choices.push((RightChoice::Ask, "Ask"));
        }
        // «Yes» предлагают, только когда ядро такое разрешение исполнит.
        if own == Decision::Allow || program.can_be_lifted {
            choices.push((RightChoice::Allow, "Yes"));
        }
        let chosen = shown_choice(his);
        let clicked = rights::switch_row(ui, config, right, &choices, chosen);
        // Решения о подключении в файл не пишут: показанное и есть последнее прошенное.
        if let Some(choice) =
            words::worth_asking(clicked, chosen.as_ref(), words::RowState::Settled)
        {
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
        let why = match rule {
            ClientRule::AllowWhileHere if his.decision != Decision::Allow => {
                Some(words::STILL_KEPT_OUT)
            }
            ClientRule::AllowWhileHere if own == Decision::Deny => Some(words::DENIED_BUT_HERE),
            ClientRule::AllowWhileHere => Some(words::UNTIL_DISCONNECT),
            ClientRule::Deny | ClientRule::Ask if is_newcomers_too => {
                Some(words::NEW_CONNECTIONS_TOO)
            }
            _ => None,
        };
        if chosen.is_none() {
            hint(ui, config, words::MIXED_ANSWERS);
        }
        if let Some(why) = why {
            hint(ui, config, why);
        }
    });
}

/// Что отмечено на переключателе подключения. `None` — строки говорят разное, и одним ответом за все не скажешь.
fn shown_choice(his: &Ruling) -> Option<RightChoice> {
    let rows = his.grants.iter();
    match rights::across(rows.map(|own| rights::choice_of(own.decision))) {
        rights::Across::Mixed => None,
        _ => Some(rights::choice_of(his.decision)),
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

    /// Выбор того же, что у программы, не оставляет отдельного решения; остальное — ровно то, что выбрали.
    #[test]
    fn a_choice_for_one_connection_becomes_the_matching_rule() {
        use RightChoice as Choice;
        let rule = |wanted, program| rule_for(wanted, program);
        assert_eq!(
            rule(Choice::Allow, Decision::Allow),
            ClientRule::AsConnector
        );
        assert_eq!(rule(Choice::Ask, Decision::Ask), ClientRule::AsConnector);
        assert_eq!(rule(Choice::Deny, Decision::Deny), ClientRule::AsConnector);
        assert_eq!(
            rule(Choice::Allow, Decision::Ask),
            ClientRule::AllowWhileHere
        );
        assert_eq!(
            rule(Choice::Allow, Decision::Deny),
            ClientRule::AllowWhileHere
        );
        assert_eq!(rule(Choice::Ask, Decision::Allow), ClientRule::Ask);
        assert_eq!(rule(Choice::Deny, Decision::Allow), ClientRule::Deny);
    }

    /// Разные ответы в разных ветках одним отмеченным сегментом не показывают.
    #[test]
    fn a_mixed_answer_marks_no_segment() {
        let row = |decision| protocol::Grant {
            right: Right::ReadSound,
            decision,
            scope: protocol::Scope::default(),
        };
        let mut his = Ruling {
            right: Right::ReadSound,
            decision: Decision::Allow,
            because: kernel::Because::Granted,
            origin: None,
            grants: vec![row(Decision::Allow), row(Decision::Deny)],
            bytes_left: None,
            can_be_lifted: false,
        };
        assert_eq!(shown_choice(&his), None);
        his.grants.truncate(1);
        assert_eq!(shown_choice(&his), Some(RightChoice::Allow));
        his.grants.clear();
        assert_eq!(shown_choice(&his), Some(RightChoice::Allow));
    }
}
