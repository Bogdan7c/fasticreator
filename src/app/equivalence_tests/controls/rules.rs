//! Что обязано доказать каждое управление само: довести до своего имени, о том, на чём стоит, один раз и не отказом. Чужая кнопка с тем же именем за него не отвечает.
//!
//! Исключения лежат в списках рядом, каждое с причиной. Лишняя строка роняет проверку так же, как недостающая: список короче жизни не бывает.
use super::{
    FOUND, HANDS, by_intents, by_other_checks,
    found::{Kind, Pressed, Record, Unpressed},
    keys,
    listed::Listed,
};
use operations::demo::Demo;
use std::collections::{BTreeMap, BTreeSet};

/// Управление и его имена — как их пишут в списках.
fn told((told, names): &Kind) -> String {
    format!("{told} [{}]", names.join(" "))
}

/// Сверяет найденное со списком исключений. `found` — что не так и где встретилось.
fn compare(found: BTreeMap<String, String>, excused: &Listed, stale: &str) {
    let new = found.iter().filter(|(own, _)| !excused.has(own));
    let new = new.map(|(own, met)| format!("{own}\t{met}"));
    let gone = excused.idle(found.keys());
    let gone = gone.iter().map(|own| format!("{stale}: {own}"));
    let wrong: Vec<String> = new.chain(gone).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Не доказавшие ничего из обещанного, и где на них нажимали.
fn silent_ones(records: &BTreeMap<Kind, Record>) -> BTreeMap<String, String> {
    let named = records.iter().filter(|((_, names), _)| !names.is_empty());
    let silent = named.filter(|((_, names), own)| !own.proves_any_of(names));
    let met = |kind: &Kind| {
        let pressed = FOUND
            .pressed
            .iter()
            .filter(|own| own.step.place.kind == *kind);
        let met: BTreeSet<String> = pressed.map(Pressed::met).collect();
        met.into_iter().collect::<Vec<_>>().join("; ")
    };
    silent.map(|(kind, _)| (told(kind), met(kind))).collect()
}

#[test]
fn a_control_proves_itself() {
    let excused = Listed::of(include_str!("self_unproven.txt"));
    compare(silent_ones(&FOUND.known), &excused, "доказало само");
}

/// Вторая дорожка, второй эффект, вторая строка: их кнопки доводят до дела так же, и о себе, а не о первой.
#[test]
fn the_second_of_the_same_is_no_worse() {
    let excused = Listed::of(include_str!("second_unproven.txt"));
    compare(silent_ones(&FOUND.second), &excused, "доказало само");
    let proven = FOUND.second.values().filter(|own| !own.proven.is_empty());
    assert!(proven.count() > 10, "вторых почти не нажимали");
}

/// У ручки бывает запасное дело: с ключами она ставит ключ, а не постоянное значение. Ставят его все ручки раздела одной дорогой, поэтому доказать довольно одной.
#[test]
fn a_spare_name_is_proven_by_a_control_alike() {
    let elsewhere: BTreeSet<String> = by_intents().into_iter().chain(by_other_checks()).collect();
    let excused = Listed::of(include_str!("spare_unproven.txt"));
    let mut spare = BTreeMap::new();
    for (told, names) in FOUND.known.keys() {
        for name in names {
            if !FOUND.proves_together(names, name) && !elsewhere.contains(name) {
                let key = format!("{name} у [{}]", names.join(" "));
                spare.entry(key).or_insert_with(|| told.clone());
            }
        }
    }
    compare(spare, &excused, "уже доказано");
}

/// Отказ — не исполнение: он ничего не доказывает, и человеку о нём говорят.
#[test]
fn a_refusal_is_told() {
    let refused = FOUND.pressed.iter().filter(|own| !own.proof.is_told);
    let refused = refused.flat_map(|own| own.proof.refused().map(move |why| (own, why)));
    let refused: BTreeMap<String, String> = refused
        .map(|(own, why)| (own.shown(), format!("{}: {why}", own.met())))
        .collect();
    compare(
        refused,
        &Listed::of(include_str!("quiet_refusals.txt")),
        "больше не молчит",
    );
}

#[test]
fn a_press_is_done_once() {
    let pressed = FOUND.pressed.iter();
    // Файлы приходят каждый своей записью: отменяют их тоже по одному.
    let pressed = pressed.filter(|own| own.control.deeds != ["media.import"]);
    let twice = pressed.filter_map(|own| Some((own, own.proof.doubled(own.is_dragged)?)));
    let twice: Vec<String> = twice
        .map(|(own, why)| format!("{} / {}: {why}", own.met(), own.shown()))
        .collect();
    assert!(twice.is_empty(), "{}", twice.join("\n"));
}

#[test]
fn a_press_is_about_what_the_control_stands_on() {
    let pressed = FOUND.pressed.iter();
    let astray = pressed.filter_map(|own| {
        let control = &own.control;
        let why = own.proof.astray(control)?;
        Some((own.shown(), format!("{}: {why}", own.met())))
    });
    let excused = Listed::of(include_str!("other_subject.txt"));
    compare(astray.collect(), &excused, "сделано о своём");
}

/// Два управления с одной подписью и одним делом на одном экране: о ком каждое, не узнать ни чтецу экрана, ни программе.
#[test]
fn the_same_controls_tell_whose_they_are() {
    let twins = FOUND.twins.iter();
    let twins = twins.map(|(kind, met)| (told(kind), met.clone()));
    let excused = Listed::of(include_str!("twins.txt"));
    compare(twins.collect(), &excused, "больше не путаются");
}

/// Увидели и не нажали: выключено во всех состояниях обхода или закрыто другим.
#[test]
fn what_was_never_reached_is_named() {
    let missed = FOUND.out_of_reach.iter();
    let missed = missed.map(|(kind, (why, met))| {
        let why = match why {
            Unpressed::Disabled => "выключено",
            Unpressed::Covered => "закрыто",
        };
        (told(kind), format!("{why}: {met}"))
    });
    let excused = Listed::of(include_str!("out_of_reach.txt"));
    compare(missed.collect(), &excused, "до него дотянулись");
}

/// Строк длинных списков, до которых обход не дошёл. Ведут они туда же, куда и первые, поэтому их не нажимают, но сколько их, сказано. Больше становится с каждым новым
/// форматом или шрифтом: тогда число поправляют вместе с ним.
const SKIPPED_ROWS_AT_MOST: usize = 120;
/// Кнопок, которые открыли что-то глубже, чем обход заходит.
const TOO_DEEP_AT_MOST: usize = 160;

#[test]
fn what_was_skipped_is_counted() {
    let rows: usize = FOUND.skipped_rows.values().sum();
    println!("не нажато строк списков: {rows}: {:?}", FOUND.skipped_rows);
    println!("не открыто вглубь: {:?}", FOUND.too_deep);
    assert!(rows <= SKIPPED_ROWS_AT_MOST, "{:?}", FOUND.skipped_rows);
    assert!(FOUND.too_deep.len() <= TOO_DEEP_AT_MOST);
}

/// Упавшее место обход не останавливает, поэтому о нём говорят здесь.
#[test]
fn the_walk_falls_nowhere() {
    println!("обошлось со второго раза: {:?}", FOUND.stumbled);
    assert!(FOUND.fallen.is_empty(), "{:?}", FOUND.fallen);
}

/// Каждое сочетание клавиш исполняет то, что обещает его действие, и ничего сверх.
#[test]
fn a_chord_does_what_its_action_names() {
    let pressed = keys::press_every_chord(&Demo::new(), HANDS);
    let excused = Listed::of(include_str!("keys.txt"));
    let mut wrong = BTreeMap::new();
    for chord in keys::chords() {
        let told = keys::told(&chord);
        let own = &pressed[&told];
        assert!(own.undeclared.is_empty(), "{told}: {:?}", own.undeclared);
        if !chord.0.action.leads_to().is_empty() && own.proven.is_empty() {
            wrong.insert(told, format!("отказы: {:?}", own.refused));
        }
    }
    compare(wrong, &excused, "сочетание исполнилось");
}

#[test]
fn zz_places() {
    for (name, panels) in &FOUND.panels {
        let panels: Vec<&str> = panels.iter().map(String::as_str).collect();
        println!("PLACE\t{name}\t{}", panels.join(" "));
    }
    let named: BTreeSet<&String> = FOUND.panels.keys().collect();
    for name in FOUND.seen.iter().filter(|name| !named.contains(name)) {
        println!("PLACE\t{name}\t?");
    }
}
