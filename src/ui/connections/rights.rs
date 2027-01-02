//! Полный список прав по группам: что выбрано, почему и с каким пределом. Виден только после явного раскрытия.
use super::{ConnectionsAction, SEGMENTS_WIDTH, aligned, words};
use crate::{
    config::AppConfig,
    session::door::{
        ConnectorView, DoorAction, RightChoice, RoleView, Subject, counts_bytes, needs_folders,
    },
    theme::fonts,
    ui::{
        settings::rows::{hint, row, wide},
        variants::words::raised,
    },
    widgets::{
        control::Availability,
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        segmented::segmented,
    },
};
use egui::{ComboBox, Ui, accesskit};
use kernel::{Because, Ruling};
use protocol::{Decision, Grant, Right};
use std::{
    ops::RangeInclusive,
    time::{SystemTime, UNIX_EPOCH},
};

/// Готовые пределы отданного. Любой другой человек называет сам.
const BYTE_LIMITS: [Option<u64>; 4] = [None, Some(100 << 20), Some(1 << 30), Some(10 << 30)];
const OTHER_LIMIT: &str = "Other…";
const MEGABYTE: u64 = 1 << 20;
/// С чего начинается свой предел, пока человек не назвал число. Не настройка: это только подсказка в поле, число тут же
/// меняют на своё.
const OWN_LIMIT: u64 = 500 * MEGABYTE;
/// Границы поля своего предела в мегабайтах: от одного до терабайта. Число вне их — опечатка, поле прижимает его к краю.
/// Не настройка: это защита от опечатки, а не выбор.
const OWN_LIMITS_MB: RangeInclusive<f64> = 1.0..=1_048_576.0;

/// Права одной программы: своё слово владельца о ней поверх роли.
pub(super) fn of_connector(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    asked: &mut Vec<ConnectionsAction>,
) {
    let worn = view.role.as_deref();
    groups(
        ui,
        config,
        |_| true,
        |ui, right| {
            let ruling = view.rulings.iter().find(|own| own.right == right);
            let Some(ruling) = ruling else {
                return;
            };
            // Ответ показывают тот, что читает ядро: строка, помнящая только убранную папку, им не является.
            let own = || {
                let grants = view.spoken.iter();
                grants.filter(move |grant| grant.right == right)
            };
            let chosen = match across(own().map(|grant| choice_of(grant.decision))) {
                Across::Same(choice) => Some(choice),
                Across::Mixed => None,
                Across::Nothing if worn.is_some() => Some(RightChoice::Usual),
                Across::Nothing => Some(RightChoice::Deny),
            };
            let mut written = view.connector.grants.iter();
            let has_folders = !view.connector.folders.is_empty()
                || written.any(|grant| grant.right == right && !grant.scope.folders.is_empty());
            let row = words::row_state(&view.unwritten, &Subject::Right(right));
            let clicked = picker(ui, config, right, chosen, worn.is_some());
            if let Some(choice) = words::worth_asking(clicked, chosen.as_ref(), row) {
                asked.push(ConnectionsAction::Ask(DoorAction::SetRight {
                    connector: view.connector.id.clone(),
                    right,
                    choice,
                }));
            }
            if chosen.is_none() {
                hint(ui, config, words::MIXED_ANSWERS);
            }
            explain(ui, config, ruling, worn);
            let is_of_right = |subject: &Subject| matches!(subject, Subject::Right(own) | Subject::Bytes(own) if *own == right);
            super::marks(ui, config, view, is_of_right);
            // Заранее, пока не нажали «Yes»; если разрешение уже упёрлось в это, так сказано причиной выше.
            let is_told = ruling.because == Because::NeedsFolder;
            if needs_folders(right) && !has_folders && !is_told {
                hint(ui, config, words::NO_FOLDER_YET);
            }
            let row = words::row_state(&view.unwritten, &Subject::Bytes(right));
            if counts_bytes(right)
                && let Some(limit) = shown_limit(own())
                && let Some(most) = byte_limit(ui, config, (limit, row))
            {
                asked.push(ConnectionsAction::Ask(DoorAction::LimitBytes {
                    connector: view.connector.id.clone(),
                    right,
                    most,
                }));
            }
        },
    );
}

/// Права роли: то, что получит каждая программа, которая её носит.
pub(super) fn of_role(
    ui: &mut Ui,
    config: &AppConfig,
    view: &RoleView,
    asked: &mut Vec<ConnectionsAction>,
) {
    groups(
        ui,
        config,
        |_| true,
        |ui, right| {
            let own = || {
                let grants = view.role.grants.iter();
                grants.filter(move |grant| grant.right == right)
            };
            let chosen = match across(own().map(|grant| choice_of(grant.decision))) {
                Across::Same(choice) => Some(choice),
                Across::Mixed => None,
                Across::Nothing => Some(RightChoice::Deny),
            };
            let row = words::row_state(&view.unwritten, &Subject::Right(right));
            let clicked = picker(ui, config, right, chosen, false);
            if let Some(choice) = words::worth_asking(clicked, chosen.as_ref(), row) {
                asked.push(ConnectionsAction::Ask(DoorAction::SetRoleRight {
                    role: view.role.id.clone(),
                    right,
                    choice,
                }));
            }
            // Пределы нескольких строк одной фразой не сказать: называют их, только когда они у всех одни.
            let limits = match across(own().map(|grant| words::limits(grant, now()))) {
                Across::Same(limits) => limits,
                Across::Mixed => Some(words::MIXED_ANSWERS.to_owned()),
                Across::Nothing => None,
            };
            under_switch(ui, config, limits, words::reveals(right));
            let is_of_right = |subject: &Subject| matches!(subject, Subject::Right(own) | Subject::Bytes(own) if *own == right);
            if words::is_saving(&view.unwritten, is_of_right) {
                hint(ui, config, words::SAVING);
            }
            let row = words::row_state(&view.unwritten, &Subject::Bytes(right));
            if counts_bytes(right)
                && let Some(limit) = shown_limit(own())
                && let Some(most) = byte_limit(ui, config, (limit, row))
            {
                asked.push(ConnectionsAction::Ask(DoorAction::LimitRoleBytes {
                    role: view.role.id.clone(),
                    right,
                    most,
                }));
            }
        },
    );
}

/// Права по группам: `is_shown` отбирает строки, `each` рисует одну. Группа без строк не показывается.
/// Группа и строка названы для чтения с экрана: одинаковые подписи и переключатели различают по ним.
pub(super) fn groups(
    ui: &mut Ui,
    config: &AppConfig,
    is_shown: impl Fn(Right) -> bool,
    mut each: impl FnMut(&mut Ui, Right),
) {
    for (group, rights) in words::GROUPS {
        if !rights.iter().any(|right| is_shown(*right)) {
            continue;
        }
        ui.scope(|ui| {
            name_group(ui, group);
            let size = config.layout.connections;
            ui.add_space(size.group_gap);
            ui.label(fonts::strong(
                group,
                size.name_size,
                config.theme.text_primary,
            ));
            for right in rights.iter().filter(|right| is_shown(**right)) {
                // Подписи у переключателей всех строк одинаковы: без имени строки egui спутал бы их.
                ui.push_id(*right, |ui| {
                    name_group(ui, words::title(*right));
                    each(ui, *right);
                });
            }
        });
    }
}

fn name_group(ui: &Ui, name: &str) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(accesskit::Role::Group);
        node.set_label(name);
    });
}

/// Что говорит о праве верхняя строка, когда своих строк под ней несколько.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Across<T> {
    Nothing,
    Same(T),
    /// Строки говорят разное: ни один ответ за всех не годится.
    Mixed,
}

pub(super) fn across<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Across<T> {
    let Some(first) = values.next() else {
        return Across::Nothing;
    };
    match values.all(|value| value == first) {
        true => Across::Same(first),
        false => Across::Mixed,
    }
}

/// Предел отданного на разрешающих строках. `None` — ограничивать нечего; внутри `None` — пределы разные.
fn shown_limit<'a>(own: impl Iterator<Item = &'a Grant>) -> Option<Option<Option<u64>>> {
    let counted = own.filter(|grant| grant.decision != Decision::Deny);
    match across(counted.map(|grant| grant.scope.most_bytes)) {
        Across::Nothing => None,
        Across::Same(most) => Some(Some(most)),
        Across::Mixed => Some(None),
    }
}

pub(super) const fn choice_of(decision: Decision) -> RightChoice {
    match decision {
        Decision::Deny => RightChoice::Deny,
        Decision::Ask => RightChoice::Ask,
        Decision::Allow => RightChoice::Allow,
    }
}

/// Переключатель одной строки. Отдаёт то, по чему щёлкнули.
fn picker(
    ui: &mut Ui,
    config: &AppConfig,
    right: Right,
    chosen: Option<RightChoice>,
    has_role: bool,
) -> Option<RightChoice> {
    let mut choices = vec![
        (RightChoice::Deny, "No"),
        (RightChoice::Ask, "Ask"),
        (RightChoice::Allow, "Yes"),
    ];
    if has_role {
        choices.insert(0, (RightChoice::Usual, "Role"));
    }
    switch_row(ui, config, right, &choices, chosen)
}

/// Строка права с сегментами из названных ответов. Отдаёт щелчок, даже по уже выбранному: просить ли о нём, решает звавший.
pub(super) fn switch_row(
    ui: &mut Ui,
    config: &AppConfig,
    right: Right,
    choices: &[(RightChoice, &str)],
    chosen: Option<RightChoice>,
) -> Option<RightChoice> {
    let choices: Vec<_> = choices
        .iter()
        .map(|(choice, label)| (Some(*choice), *label))
        .collect();
    // Без ответа за всех не отмечен ни один сегмент.
    let mut wanted = chosen;
    let mut clicked = None;
    row(ui, config, words::title(right), |knob| {
        wide(knob, SEGMENTS_WIDTH, |knob| {
            clicked = segmented(knob, &choices, &mut wanted, config).flatten();
        });
    });
    clicked
}

/// Почему выходит так, если переключатель этого не говорит, где действует и что станет видно.
fn explain(ui: &mut Ui, config: &AppConfig, ruling: &Ruling, worn: Option<&str>) {
    let why = words::shown_reason(ruling, worn);
    let reach = words::reach(ruling, now());
    let told: Vec<String> = why.into_iter().chain(reach).collect();
    let told = (!told.is_empty()).then(|| told.join(" · "));
    under_switch(ui, config, told, words::reveals(ruling.right));
}

/// Пояснение в колонке под переключателем. Нечего сказать — строки нет.
fn under_switch(ui: &mut Ui, config: &AppConfig, why: Option<String>, reveals: Option<&str>) {
    let why = why.map(|why| raised(&why));
    let told = match (why, reveals) {
        (Some(why), Some(reveals)) => format!("{why}. {reveals}"),
        (Some(why), None) => why,
        (None, Some(reveals)) => reveals.to_owned(),
        (None, None) => return,
    };
    hint(ui, config, &told);
}

/// Сколько всего можно отдать. `Some` — выбрали другое, а по незаписанной строке — и то же. `shown` без значения — у строк
/// пределы разные.
fn byte_limit(
    ui: &mut Ui,
    config: &AppConfig,
    (shown, state): (Option<Option<u64>>, words::RowState),
) -> Option<Option<u64>> {
    let told = |most: Option<u64>| most.map_or_else(|| "No limit".to_owned(), words::size);
    let is_mixed = shown.is_none();
    let most = shown.flatten();
    // «Other…» при готовом числе помнит окно: само число об этом не говорит.
    let picked = ui.make_persistent_id("own_byte_limit");
    let was_picked: bool = ui.data(|memory| memory.get_temp(picked).unwrap_or(false));
    // Число не из списка — из файла или названное раньше — показывают полем и без нового выбора.
    let own = most.filter(|_| was_picked || !BYTE_LIMITS.contains(&most));
    let mut wanted = None;
    row(ui, config, "  Give out at most", |knob| {
        aligned(knob);
        let selected = match own {
            _ if is_mixed => words::MIXED_LIMITS.to_owned(),
            Some(_) => OTHER_LIMIT.to_owned(),
            None => told(most),
        };
        let list = ComboBox::from_id_salt("most_bytes")
            .selected_text(selected)
            .width(config.layout.connections.limit_width);
        list.show_ui(knob, |list| {
            for choice in BYTE_LIMITS {
                let is_chosen = !is_mixed && own.is_none() && choice == most;
                if list.selectable_label(is_chosen, told(choice)).clicked() {
                    list.data_mut(|memory| memory.insert_temp(picked, false));
                    let shown_one = (!is_mixed).then_some(&most);
                    wanted = words::worth_asking(Some(choice), shown_one, state);
                }
            }
            if list.selectable_label(own.is_some(), OTHER_LIMIT).clicked() {
                list.data_mut(|memory| memory.insert_temp(picked, true));
                wanted = most.is_none().then_some(Some(OWN_LIMIT));
            }
        });
        if let Some(bytes) = own {
            wanted = own_limit(knob, config, bytes).map(Some).or(wanted);
        }
    });
    wanted
}

/// Поле своего предела в мегабайтах. `Some` — названо другое число.
fn own_limit(ui: &mut Ui, config: &AppConfig, bytes: u64) -> Option<u64> {
    let spec = NumberSpec::new("own_megabytes", "Own limit in MB")
        .range(OWN_LIMITS_MB)
        .suffix(" MB")
        .width(config.layout.connections.own_limit_width);
    let value = NumberValue::Single(bytes as f64 / MEGABYTE as f64);
    let field = NumberField::new(spec, value, config);
    match field.show(ui, Availability::enabled()).edit {
        // Поле уже прижало число к своим границам и округлило до целых мегабайт.
        NumberEdit::Changed(megabytes) => Some(megabytes as u64 * MEGABYTE),
        NumberEdit::Unchanged => None,
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::Scope;

    fn grant(decision: Decision, most_bytes: Option<u64>) -> Grant {
        Grant {
            right: Right::ReadSources,
            decision,
            scope: Scope {
                most_bytes,
                ..Scope::default()
            },
        }
    }

    /// Строки об одном праве говорят разное — верхняя не повторяет первую, а говорит, что разное.
    #[test]
    fn the_top_row_does_not_answer_for_rows_that_differ() {
        let rows = [
            grant(Decision::Allow, Some(MEGABYTE)),
            grant(Decision::Ask, None),
        ];
        let choices = rows.iter().map(|grant| choice_of(grant.decision));
        assert_eq!(across(choices), Across::Mixed);
        assert_eq!(shown_limit(rows.iter()), Some(None));
        assert_eq!(shown_limit(rows[..1].iter()), Some(Some(Some(MEGABYTE))));
        assert_eq!(shown_limit([grant(Decision::Deny, None)].iter()), None);
    }
}
