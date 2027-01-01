//! Управления окна и имена языка, до которых они доводят.
//!
//! Список управлений никто не пишет: его собирает рука, которая обходит окно во всех состояниях и нажимает на всё, до чего дотягивается. Каждое нажатие
//! отвечает, что исполнило ядро, и это сверяют с тем, что управление говорит о себе само ([`crate::widgets::deed`]). Так «та же дорога» доказана, а не
//! заявлена, и новая кнопка без имени, имя без кнопки и имя не той кнопки роняют проверку.
mod around;
mod hand;
mod listed;
mod screen;
mod states;

use super::{coverage::doing_names, intents};
use crate::ui::editor_request::SHORTCUTS;
use hand::Found;
use listed::Listed;
use operations::demo::Demo;
use serde_json::Value;
use std::{collections::BTreeSet, sync::LazyLock};

/// Сколько окон ведут сразу. Это не настройка: проверка, которая нажимает на всё подряд, в одни руки шла бы четверть часа.
const HANDS: usize = 6;

/// Обход один на все проверки.
static FOUND: LazyLock<Found> =
    LazyLock::new(|| hand::press_everything(&Demo::new(), HANDS, by_intents()));

/// Все имена, которые умеет назвать программа: те, что исполняет и ядро без окна, и те, что есть только с ним.
fn every_name() -> BTreeSet<String> {
    let described: Value =
        serde_json::from_str(include_str!("../../../../docs/core/program.json")).unwrap();
    let actions = described["actions"].as_array().unwrap().iter();
    let actions = actions.map(|own| own["id"].as_str().unwrap().to_owned());
    doing_names().into_iter().chain(actions).collect()
}

/// Имена, которые намерения проходят окном от нажатия до итога.
fn by_intents() -> BTreeSet<String> {
    let covered = intents::all().flat_map(|intent| intent.covers.iter().copied());
    covered.map(str::to_owned).collect()
}

/// Имена, которые называют управления и клавиши.
fn promised() -> BTreeSet<String> {
    let on_screen = FOUND.promised();
    let keys = SHORTCUTS.iter().flat_map(|own| own.action.leads_to());
    on_screen
        .into_iter()
        .chain(keys.map(|name| (*name).to_owned()))
        .collect()
}

#[test]
fn every_state_of_the_window_opens() {
    hand::open_everything(&Demo::new());
}

#[test]
fn a_control_names_what_it_does() {
    let silent: Vec<String> = FOUND
        .pressed
        .iter()
        .filter(|own| !own.undeclared().is_empty())
        .map(|own| {
            format!(
                "{}: {} {} довело до {:?}, а называет {:?}",
                own.state,
                own.way.join(" / "),
                own.control.told(),
                own.undeclared(),
                own.control.deeds
            )
        })
        .collect();
    assert!(silent.is_empty(), "{}", silent.join("\n"));
}

/// Обещанное доказано нажатием: в обходе или намерением с начала до конца. Остальное названо с причиной.
#[test]
fn a_promise_of_a_control_is_kept() {
    let all = every_name();
    let unproven = Listed::of(include_str!("unproven.txt"));
    let proven: BTreeSet<String> = FOUND.reached().chain(by_intents()).collect();
    let mut wrong = Vec::new();
    for name in &promised() {
        if !all.contains(name) {
            wrong.push(format!("такого имени в языке нет: {name}"));
        } else if !proven.contains(name) && !unproven.has(name) {
            wrong.push(format!("никакое нажатие до него не довело: {name}"));
        }
    }
    for name in unproven.keys() {
        if proven.contains(name) {
            wrong.push(format!("уже доказано, строка лишняя: {name}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_deed_has_a_control_or_a_reason() {
    let absent = Listed::of(include_str!("no_control.txt"));
    let promised = promised();
    let mut wrong = Vec::new();
    for name in every_name() {
        match (promised.contains(&name), absent.has(&name)) {
            (false, false) => wrong.push(format!("нет ни управления, ни причины: {name}")),
            (true, true) => wrong.push(format!("управление есть, строка лишняя: {name}")),
            _ => {}
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Управление без имени, которое ни до чего не довело, — это дело самого окна. Какое, названо: иначе забытая кнопка сошла бы за такую.
#[test]
fn what_stays_in_the_window_is_named() {
    let known = Listed::of(include_str!("window_only.txt"));
    let silent: BTreeSet<String> = FOUND.staying();
    let wrong: Vec<&String> = silent.iter().filter(|own| !known.has(own)).collect();
    assert!(
        wrong.is_empty(),
        "ни до чего не довели и не названы: {wrong:#?}"
    );
    let stale: Vec<&String> = known.keys().filter(|own| !silent.contains(*own)).collect();
    assert!(stale.is_empty(), "таких управлений уже нет: {stale:#?}");
}
