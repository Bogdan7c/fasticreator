//! Что обязано доказать каждое управление само: довести до своего имени, о том, на чём стоит, один раз и не отказом. Чужая кнопка с тем же именем за него не отвечает.
//!
//! Исключения лежат в списках рядом, каждое с причиной. Строка об управлении, которого больше нет, роняет проверку так же, как недостающая.
use super::{
    FOUND, HANDS, by_intents, by_other_checks, doing_names,
    found::{Kind, Pressed, Record, Unpressed, listed},
    hand, keys,
    listed::Listed,
};
use crate::app::window_desk;
use operations::demo::Demo;
use std::collections::{BTreeMap, BTreeSet};

/// Сверяет найденное со списком исключений. `found` — что не так и где встретилось, `all` — всё, о ком этот список вообще говорит.
///
/// Строка списка бывает верна не во всяком состоянии окна, а до какого из них рука дойдёт первой, решает случай. Поэтому лишняя она, когда нет самого управления, а не когда в этот раз
/// обошлось.
fn compare(found: BTreeMap<String, String>, excused: &Listed, all: &BTreeSet<String>) {
    let new = found.iter().filter(|(own, _)| !excused.has(own));
    let new = new.map(|(own, met)| format!("{own}\t{met}"));
    let gone = excused.idle(all.iter());
    let gone = gone.iter().map(|own| format!("такого уже нет: {own}"));
    let wrong: Vec<String> = new.chain(gone).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Все управления с их именами.
fn everyone() -> BTreeSet<String> {
    let rows = FOUND.known.keys().chain(FOUND.second.keys());
    let kinds = rows.chain(FOUND.out_of_reach.keys()).chain(&FOUND.met);
    kinds.map(listed).collect()
}

/// Все нажатые, как их зовут в списках о нажатиях.
fn everyone_pressed() -> BTreeSet<String> {
    FOUND.pressed.iter().map(Pressed::shown).collect()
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
    silent.map(|(kind, _)| (listed(kind), met(kind))).collect()
}

#[test]
fn a_control_proves_itself() {
    let excused = Listed::of(include_str!("self_unproven.txt"));
    compare(silent_ones(&FOUND.known), &excused, &everyone());
}

/// Вторая дорожка, второй эффект, вторая строка: их кнопки доводят до дела так же, и о себе, а не о первой.
#[test]
fn the_second_of_the_same_is_no_worse() {
    let excused = Listed::of(include_str!("second_unproven.txt"));
    compare(silent_ones(&FOUND.second), &excused, &everyone());
    let proven = FOUND.second.values().filter(|own| !own.proven.is_empty());
    assert!(proven.count() > 10, "вторых почти не нажимали");
}

/// У ручки бывает запасное дело: с ключами она ставит ключ, а не постоянное значение. Ставят его все ручки раздела одной дорогой, поэтому доказать довольно одной.
#[test]
fn a_spare_name_is_proven_by_a_control_alike() {
    let elsewhere: BTreeSet<String> = by_intents().into_iter().chain(by_other_checks()).collect();
    let excused = Listed::of(include_str!("spare_unproven.txt"));
    let (mut spare, mut all) = (BTreeMap::new(), BTreeSet::new());
    for (told, names) in FOUND.known.keys() {
        for name in names {
            let key = format!("{name} у [{}]", names.join(" "));
            if !FOUND.proves_together(names, name) && !elsewhere.contains(name) {
                spare.entry(key.clone()).or_insert_with(|| told.clone());
            }
            all.insert(key);
        }
    }
    compare(spare, &excused, &all);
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
        &everyone_pressed(),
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
    compare(astray.collect(), &excused, &everyone_pressed());
}

/// Тот же обход одной кнопки у двух дорожек: за секунды видно, что чужой адрес он ловит. Поломку сюда вносит `cargo xtask selftest`: целый обход ради неё шёл бы полчаса.
#[test]
fn the_same_button_of_another_track_takes_its_own() {
    let found = hand::press_one(&Demo::new(), "клип «Лид»", "Lock / unlock track");
    let locks = found.pressed.iter();
    let locks = locks.filter(|own| own.control.deeds == ["track.set_locked"]);
    let locks: Vec<&Pressed> = locks.collect();
    assert!(locks.len() > 1, "кнопка есть у каждой дорожки");
    for own in locks {
        let proof = &own.proof;
        assert_eq!(proof.astray(&own.control), None, "{}", own.met());
        assert_eq!(proof.doubled(own.is_dragged), None, "{}", own.met());
        assert_eq!(proof.proven().count(), 1, "{}", own.met());
    }
}

/// Два управления с одной подписью и одним делом на одном экране: о ком каждое, не узнать ни чтецу экрана, ни программе.
#[test]
fn the_same_controls_tell_whose_they_are() {
    let twins = FOUND.twins.iter();
    let twins = twins.map(|(kind, met)| (listed(kind), met.clone()));
    let excused = Listed::of(include_str!("twins.txt"));
    compare(twins.collect(), &excused, &everyone());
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
        (listed(kind), format!("{why}: {met}"))
    });
    let excused = Listed::of(include_str!("out_of_reach.txt"));
    compare(missed.collect(), &excused, &everyone());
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
    assert!(FOUND.fallen.is_empty(), "{:?}", FOUND.fallen);
}

/// Каждое сочетание клавиш исполняет то, что обещает его действие, и ничего сверх.
#[test]
fn a_chord_does_what_its_action_names() {
    let pressed = keys::press_every_chord(&Demo::new(), HANDS);
    let excused = Listed::of(include_str!("keys.txt"));
    let (mut wrong, mut undeclared) = (BTreeMap::new(), Vec::new());
    for chord in keys::chords() {
        let told = keys::told(&chord);
        let own = &pressed[&told];
        if !own.undeclared.is_empty() {
            undeclared.push(format!("{told}: {:?}", own.undeclared));
        }
        if !chord.0.action.leads_to().is_empty() && own.proven.is_empty() {
            wrong.insert(told, format!("отказы: {:?}", own.refused));
        }
    }
    assert!(undeclared.is_empty(), "{}", undeclared.join("\n"));
    let all = keys::chords().map(|chord| keys::told(&chord)).collect();
    compare(wrong, &excused, &all);
}

/// Таблица «в какой панели бывает управление» отвечает человеку и программе, где искать. Каждую строку подтверждает окно: новая панель без строки роняет проверку, и новое имя без
/// строки — тоже. Не увидел обход только тех управлений, до которых рука доходит в других проверках, и тех, что открываются нажатием: зайдёт он в меню одной панели или другой,
/// решает порядок рук.
#[test]
fn the_panels_of_every_deed_are_known() {
    let told: BTreeMap<String, BTreeSet<String>> = window_desk::PANELS_OF_DEEDS
        .lines()
        .filter_map(|row| row.split_once('\t'))
        .map(|(name, panels)| {
            let panels = panels.split(' ').map(str::to_owned);
            (name.to_owned(), panels.collect())
        })
        .collect();
    let elsewhere: BTreeSet<String> = by_intents().into_iter().chain(by_other_checks()).collect();
    let absent = Listed::of(include_str!("no_control.txt"));
    let on_screen = FOUND.panels();
    let names: BTreeSet<String> = told.keys().chain(on_screen.keys()).cloned().collect();
    let names: BTreeSet<String> = names.into_iter().chain(doing_names()).collect();
    let nowhere = (BTreeSet::new(), BTreeMap::new());
    let wrong = names.into_iter().filter_map(|name| {
        let told = told.get(&name).unwrap_or(&nowhere.0);
        let seen = on_screen.get(&name).unwrap_or(&nowhere.1);
        let new = seen.iter().filter(|(panel, _)| !told.contains(*panel));
        let new: Vec<String> = new.map(|(panel, who)| format!("{panel} ({who})")).collect();
        let gone: Vec<&String> = told.iter().filter(|own| !seen.contains_key(*own)).collect();
        let is_right = match (told.is_empty(), seen.is_empty()) {
            (false, false) => new.is_empty() && (gone.is_empty() || !FOUND.at_once.contains(&name)),
            (false, true) => elsewhere.contains(&name),
            (true, false) => false,
            (true, true) => absent.has(&name),
        };
        (!is_right).then(|| format!("{name}: не названо {new:?}, не видно {gone:?}"))
    });
    let wrong: Vec<String> = wrong.collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
