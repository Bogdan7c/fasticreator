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
mod rules;
mod screen;
mod states;

use super::{coverage::doing_names, intents};
use crate::{app::reached, test_support::TempDir, ui::editor_request::SHORTCUTS};
use found::Found;
use listed::Listed;
use operations::demo::Demo;
use serde_json::Value;
use std::{collections::BTreeSet, process::Command, sync::LazyLock};

/// Сколько окон ведут сразу. Это не настройка: проверка, которая нажимает на всё подряд, в одни руки шла бы четверть часа.
const HANDS: usize = 6;

/// Обход один на все проверки.
static FOUND: LazyLock<Found> = LazyLock::new(|| {
    let proven = by_intents().into_iter().chain(by_other_checks());
    hand::press_everything(&Demo::new(), HANDS, proven.collect())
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
    hand::open_everything(&Demo::new());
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
    let stale = known.idle(silent.keys());
    let stale = stale
        .iter()
        .map(|own| format!("такого управления уже нет: {own}"));
    let wrong: Vec<String> = unnamed.chain(stale).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn zz_dump() {
    use std::fmt::Write as _;
    let mut out = String::new();
    let f = &*FOUND;
    let started = std::time::Instant::now();
    for (kind, own) in &f.known {
        let missing: Vec<_> = kind.1.iter().filter(|n| !own.proven.contains(*n)).collect();
        if !missing.is_empty() {
            let any = own.proves_any_of(&kind.1);
            write!(out, "{}", if any { "PART_" } else { "NONE_" }).unwrap();
            writeln!(
                out,
                "OWN\t{}\t{:?}\tpressed {} proven {:?}",
                kind.0, missing, own.times, own.proven
            )
            .unwrap();
        }
    }
    for (kind, own) in &f.second {
        writeln!(
            out,
            "SECOND\t{}\t{:?}\tpressed {} proven {:?}",
            kind.0, kind.1, own.times, own.proven
        )
        .unwrap();
    }
    for own in &f.pressed {
        for why in own.proof.refused() {
            writeln!(out, "REFUSED\t{}\t{}\t{}", own.shown(), own.met(), why).unwrap();
        }
        if let Some(why) = own.proof.doubled(own.is_dragged) {
            writeln!(out, "DOUBLED\t{}\t{}\t{}", own.shown(), own.met(), why).unwrap();
        }
        if let Some(why) = own.proof.astray(&own.control) {
            writeln!(out, "ASTRAY\t{}\t{}\t{}", own.shown(), own.met(), why).unwrap();
        }
        for made in &own.proof.made {
            if matches!(made.end, proof::Verdict::Waits) {
                writeln!(out, "WAITS\t{}\t{}\t{}", own.shown(), own.met(), made.name).unwrap();
            }
        }
    }
    for (kind, met) in &f.twins {
        writeln!(out, "TWIN\t{}\t{:?}\t{met}", kind.0, kind.1).unwrap();
    }
    for (kind, (why, met)) in &f.out_of_reach {
        writeln!(out, "OUT\t{}\t{:?}\t{why:?} {met}", kind.0, kind.1).unwrap();
    }
    for (list, count) in &f.skipped_rows {
        writeln!(out, "ROWS\t{list}\t{count}").unwrap();
    }
    for deep in &f.too_deep {
        writeln!(out, "DEEP\t{deep}").unwrap();
    }
    for (chord, own) in keys::press_every_chord(&Demo::new(), HANDS) {
        writeln!(out, "KEY\t{chord}\t{own:?}").unwrap();
    }
    writeln!(out, "TIME keys {:?}", started.elapsed()).unwrap();
    std::fs::write(std::env::var("FASTI_DUMP").unwrap(), out).unwrap();
}

#[test]
fn zz_some() {
    let names = std::env::var("FASTI_STATES").unwrap();
    let names: Vec<String> = names.split(';').map(str::to_owned).collect();
    let label = std::env::var("FASTI_LABEL").unwrap();
    let _ = hand::ONLY.set(label.clone());
    let found = hand::press_in(&Demo::new(), HANDS, &names);
    for (kind, met) in &found.twins {
        println!("TWIN {kind:?} {met}");
    }
    for (kind, own) in found.known.iter().chain(&found.second).chain(&found.rows) {
        if kind.0.contains(&label) {
            println!("KNOWN {kind:?} {own:?}");
        }
    }
    for (kind, own) in &found.out_of_reach {
        if kind.0.contains(&label) {
            println!("OUT {kind:?} {own:?}");
        }
    }
    for own in &found.pressed {
        if own.control.label.contains(&label) || own.way.iter().any(|way| way.contains(&label)) {
            println!(
                "PRESSED {} / {} {:?} -> {:?}",
                own.met(),
                own.shown(),
                own.control.place,
                own.proof
                    .made
                    .iter()
                    .map(|m| (&m.name, &m.end))
                    .collect::<Vec<_>>()
            );
        }
    }
}
