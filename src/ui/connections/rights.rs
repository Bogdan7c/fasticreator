//! Полный список прав по группам: что выбрано, почему и с каким пределом. Виден только после явного раскрытия.
use super::{ConnectionsAction, SEGMENTS_WIDTH, aligned, words};
use crate::{
    config::AppConfig,
    session::door::{
        ConnectorView, DoorAction, RightChoice, RightStanding, RoleView, Source, counts_bytes,
        needs_folders,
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
use protocol::{Decision, Right};
use std::{
    ops::RangeInclusive,
    time::{SystemTime, UNIX_EPOCH},
};

const LIMIT_WIDTH: f32 = 150.0;
const OWN_WIDTH: f32 = 90.0;
/// Готовые пределы отданного. Любой другой человек называет сам.
const BYTE_LIMITS: [Option<u64>; 4] = [None, Some(100 << 20), Some(1 << 30), Some(10 << 30)];
const OTHER_LIMIT: &str = "Other…";
const MEGABYTE: u64 = 1 << 20;
/// С чего начинается свой предел, пока человек не назвал число.
const OWN_LIMIT: u64 = 500 * MEGABYTE;
/// Границы поля своего предела в мегабайтах: от одного до терабайта. Число вне их — опечатка, поле прижимает его к краю.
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
                None if worn.is_some() => RightChoice::Usual,
                None => RightChoice::Deny,
            };
            let has_folders = !view.connector.folders.is_empty()
                || own.is_some_and(|grant| !grant.scope.folders.is_empty());
            if let Some(choice) = picker(ui, config, right, chosen, worn.is_some()) {
                asked.push(ConnectionsAction::Ask(DoorAction::SetRight {
                    connector: view.connector.id.clone(),
                    right,
                    choice,
                }));
            }
            explain(ui, config, standing, worn);
            // Заранее, пока не нажали «Yes»; если разрешение уже упёрлось в это, так сказано причиной выше.
            let is_told = standing.source == Source::NeedsFolder;
            if needs_folders(right) && !has_folders && !is_told {
                hint(ui, config, words::NO_FOLDER_YET);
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
            let own = view.role.grants.iter().find(|grant| grant.right == right);
            let chosen = own.map_or(RightChoice::Deny, |grant| choice_of(grant.decision));
            if let Some(choice) = picker(ui, config, right, chosen, false) {
                asked.push(ConnectionsAction::Ask(DoorAction::SetRoleRight {
                    role: view.role.id.clone(),
                    right,
                    choice,
                }));
            }
            let limits = own.and_then(|grant| words::limits(grant, now()));
            under_switch(ui, config, limits, words::reveals(right));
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
            ui.add_space(8.0);
            ui.label(fonts::strong(group, 13.0, config.theme.text_primary));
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

pub(super) const fn choice_of(decision: Decision) -> RightChoice {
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

/// Строка права с сегментами из названных ответов.
pub(super) fn switch_row(
    ui: &mut Ui,
    config: &AppConfig,
    right: Right,
    choices: &[(RightChoice, &str)],
    chosen: RightChoice,
) -> Option<RightChoice> {
    let mut wanted = chosen;
    row(ui, config, words::title(right), |knob| {
        wide(knob, SEGMENTS_WIDTH, |knob| {
            segmented(knob, choices, &mut wanted, config);
        });
    });
    (wanted != chosen).then_some(wanted)
}

/// Почему выходит так, если переключатель этого не говорит, пределы и что станет видно.
fn explain(ui: &mut Ui, config: &AppConfig, standing: &RightStanding, worn: Option<&str>) {
    let limits = standing.grant.as_ref();
    // О пределах того, что не действует, говорить нечего.
    let limits = limits.filter(|_| standing.decision != Decision::Deny);
    let limits = limits.and_then(|grant| words::limits(grant, now()));
    let why = words::shown_reason(standing, worn);
    let told: Vec<String> = why.into_iter().chain(limits).collect();
    let told = (!told.is_empty()).then(|| told.join(" · "));
    under_switch(ui, config, told, words::reveals(standing.right));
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

/// Сколько всего можно отдать. `Some` — выбрали другое.
fn byte_limit(ui: &mut Ui, config: &AppConfig, most: Option<u64>) -> Option<Option<u64>> {
    let told = |most: Option<u64>| most.map_or_else(|| "No limit".to_owned(), words::size);
    // «Other…» при готовом числе помнит окно: само число об этом не говорит.
    let picked = ui.make_persistent_id("own_byte_limit");
    let was_picked: bool = ui.data(|memory| memory.get_temp(picked).unwrap_or(false));
    // Число не из списка — из файла или названное раньше — показывают полем и без нового выбора.
    let own = most.filter(|_| was_picked || !BYTE_LIMITS.contains(&most));
    let mut wanted = None;
    row(ui, config, "  Give out at most", |knob| {
        aligned(knob);
        let selected = own.map_or_else(|| told(most), |_| OTHER_LIMIT.to_owned());
        let list = ComboBox::from_id_salt("most_bytes")
            .selected_text(selected)
            .width(LIMIT_WIDTH);
        list.show_ui(knob, |list| {
            for choice in BYTE_LIMITS {
                let is_chosen = own.is_none() && choice == most;
                if list.selectable_label(is_chosen, told(choice)).clicked() {
                    list.data_mut(|memory| memory.insert_temp(picked, false));
                    wanted = (choice != most).then_some(choice);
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
        .width(OWN_WIDTH);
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
