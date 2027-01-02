//! Управления окна и имена языка, до которых они доводят.
//!
//! Список управлений никто не пишет: его собирает рука, которая обходит окно во всех состояниях и нажимает на всё, до чего дотягивается. Каждое нажатие
//! отвечает, что исполнило ядро, и это сверяют с тем, что управление говорит о себе само ([`crate::widgets::deed`]). Так «та же дорога» доказана, а не
//! заявлена, и новая кнопка без имени, имя без кнопки и имя не той кнопки роняют проверку.
mod again;
mod around;
mod found;
mod gestures;
mod hand;
mod keys;
mod listed;
mod proof;
mod rounds;
mod rules;
mod screen;
mod states;

use super::{coverage::doing_names, intents};
use crate::{app::reached, test_support::TempDir, ui::editor_request::SHORTCUTS};
use found::Found;
use hand::{Ground, Looked};
use listed::Listed;
use serde_json::Value;
use std::{collections::BTreeSet, process::Command, sync::LazyLock};

/// Сколько окон ведут сразу. Это не настройка: проверка, которая нажимает на всё подряд, в одни руки шла бы четверть часа.
const HANDS: usize = 6;

static GROUND: LazyLock<Ground> = LazyLock::new(Ground::new);

static LOOKED: LazyLock<Looked> = LazyLock::new(|| hand::look(&GROUND, HANDS));

/// Обход один на все проверки.
static FOUND: LazyLock<Found> = LazyLock::new(|| {
    let proven = by_intents().into_iter().chain(by_other_checks());
    hand::press_everything(&GROUND, &LOOKED, HANDS, proven.collect())
});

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

/// Жесты, которых обход не повторит: потянуть за кадр, нарисовать, дважды щёлкнуть. Их делают другие проверки окна, и какая что доказывает, названо.
fn elsewhere() -> Listed {
    Listed::of(include_str!("elsewhere.txt"))
}

fn by_other_checks() -> BTreeSet<String> {
    elsewhere().keys().cloned().collect()
}

/// Так начинается причина, которая сама — проверка.
const CHECK: &str = "app::";

/// Имена, которые обязана доказать названная проверка: хоть одно из имён управления `Button «Cut» [clip.cut]`, а у запасного имени `key.set у […]` — его само.
fn names_in(control: &str) -> Vec<&str> {
    if let Some((name, _)) = control.split_once(" у [") {
        return vec![name];
    }
    let (_, names) = control
        .rsplit_once('[')
        .expect("у управления в списке названы имена");
    names.trim_end_matches(']').split(' ').collect()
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
    assert!(LOOKED.broken.is_empty(), "{:?}", LOOKED.broken);
}

#[test]
fn a_control_names_what_it_does() {
    let pressed = FOUND.pressed.iter();
    let silent: Vec<String> = pressed
        .filter_map(|own| {
            let declared = own.control.deeds.iter().map(String::as_str);
            let undeclared = own.proof.undeclared(declared);
            (!undeclared.is_empty()).then(|| {
                let (who, names) = (own.control.told(), &own.control.deeds);
                let met = own.met();
                format!("{met} / {who} довело до {undeclared:?}, а называет {names:?}")
            })
        })
        .collect();
    assert!(silent.is_empty(), "{}", silent.join("\n"));
}

/// Обещанное доказано нажатием: в обходе или намерением с начала до конца. Остальное названо с причиной.
#[test]
fn a_promise_of_a_control_is_kept() {
    let all = every_name();
    let unproven = Listed::of(include_str!("unproven.txt"));
    let proven = FOUND.reached().chain(by_intents());
    let proven: BTreeSet<String> = proven.chain(by_other_checks()).collect();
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

/// Названная проверка и правда доводит руку до имени. Её исполняют отдельным процессом: там она пишет, что исполнило окно. Так же сверяют и управления, которые обход
/// не доказал, а причиной названа проверка.
#[test]
fn a_gesture_tried_elsewhere_reaches_its_name() {
    let excused = [
        Listed::of(include_str!("self_unproven.txt")),
        Listed::of(include_str!("second_unproven.txt")),
        Listed::of(include_str!("spare_unproven.txt")),
    ];
    let controls: Vec<(Vec<&str>, &String)> = excused
        .iter()
        .flat_map(Listed::rows)
        .filter(|(_, why)| why.starts_with(CHECK))
        .map(|(control, check)| (names_in(control), check))
        .collect();
    let folder = TempDir::new("controls-elsewhere");
    let written = folder.file("reached");
    let elsewhere = elsewhere();
    let checks = elsewhere.rows().map(|(_, check)| check);
    let checks: BTreeSet<&String> = checks.chain(controls.iter().map(|own| own.1)).collect();
    let mut process = Command::new(std::env::current_exe().unwrap());
    let told = engine::test_program::lives_in(&mut process, folder.path())
        .arg("--exact")
        .args(&checks)
        .env(reached::WRITTEN_TO, &written)
        .output()
        .unwrap();
    assert!(
        told.status.success(),
        "{}",
        String::from_utf8_lossy(&told.stdout)
    );
    let written = std::fs::read_to_string(written).unwrap();
    let written: BTreeSet<&str> = written.lines().collect();
    let is_reached =
        |check: &str, name: &str| written.contains(format!("{check}\t{name}").as_str());
    let gestures = elsewhere.rows();
    let gestures = gestures.filter(|(name, check)| !is_reached(check, name));
    let gestures = gestures.map(|(name, check)| format!("{check} не доводит до {name}"));
    let controls = controls.iter();
    let controls =
        controls.filter(|(names, check)| !names.iter().any(|name| is_reached(check, name)));
    let controls =
        controls.map(|(names, check)| format!("{check} не доводит ни до одного из {names:?}"));
    let wrong: Vec<String> = gestures.chain(controls).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_deed_has_a_control_or_a_reason() {
    let absent = Listed::of(include_str!("no_control.txt"));
    // Намерение прошло им с начала до конца — управление есть, хотя обход его и не встретил: двойной щелчок по ячейке, например.
    let promised = promised().into_iter().chain(by_intents());
    let promised: BTreeSet<String> = promised.chain(by_other_checks()).collect();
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
    let silent = FOUND.staying();
    let unnamed = silent.iter().filter(|(own, _)| !known.has(own));
    let unnamed =
        unnamed.map(|(own, met)| format!("ни до чего не довело и не названо: {own} ({met})"));
    // Нажатое в этот раз могло и довести до дела, а до другого не дошла очередь: лишняя строка та, у которой нет самого управления.
    let mut all: BTreeSet<String> = FOUND.pressed.iter().map(found::Pressed::shown).collect();
    all.extend(FOUND.met.iter().map(|(told, _)| told.clone()));
    let stale = known.idle(all.iter());
    let stale = stale
        .iter()
        .map(|own| format!("такого управления уже нет: {own}"));
    let wrong: Vec<String> = unnamed.chain(stale).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
