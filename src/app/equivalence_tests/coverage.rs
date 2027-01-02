//! Чего стенд ещё не сравнивает. Каждая команда и каждое действие ядра либо есть в намерениях, либо названы в `uncovered.txt`
//! с причиной: новое имя без строки роняет проверку, а список только убывает.
use super::{intents, stand};
use protocol::{CapabilityKind, Request, ServerMessage};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const LISTED: &str = include_str!("uncovered.txt");

/// Сколько имён ещё не сравнивается. Добавили намерение — число уменьшают вместе со списком; расти ему нельзя.
///
/// Одно исключение, с 243 до 244: `voice.set_aside`. Окно зовёт его, только когда сменили проект, а смена проекта рвёт ленту событий стенда, и сравнивать руку с программой не с чем. Саму
/// службу доказывает `a_restored_recording_nobody_took_is_offered_again`, дорогу окна — `a_restored_recording_stays_with_the_project_it_was_for`.
const UNCOVERED_AT_MOST: usize = 244;

const NO_PATH: &str = "нет пути в окне";
const NOT_YET: &str = "ещё не сделано";
/// Дальше — имя, которое сравнивается и идёт из окна той же дорогой.
const SAME_ROAD: &str = "та же дорога, что ";
/// Дальше — проверки окна и программы порознь: чтобы такое случилось, здесь не хватает подставного срыва или полок с готовыми кадрами.
const PROVED: &str = "доказывают ";

/// Всё, что меняет проект или делает что-то вне него. Чтения и ресурсы сравнивает сам стенд.
pub(super) fn doing_names() -> BTreeSet<String> {
    let (host, _bare) = stand::bare_kernel_of_nothing();
    let mut asker = stand::direct(&host, "coverage");
    let list = match asker.ask(Request::Capabilities) {
        Ok(ServerMessage::Capabilities { list, .. }) => list,
        other => panic!("ждали описание возможностей: {other:?}"),
    };
    let doing = list.into_iter().filter(|own| {
        matches!(
            own.kind,
            CapabilityKind::Command | CapabilityKind::Action | CapabilityKind::Job
        )
    });
    doing.map(|own| own.id).collect()
}

#[test]
fn what_is_not_compared_is_named_and_only_shrinks() {
    let all = doing_names();
    let covered: BTreeSet<&str> = intents::all()
        .flat_map(|intent| intent.covers.iter().copied())
        .collect();
    let listed: BTreeMap<&str, &str> = LISTED
        .lines()
        .map(|line| line.split_once('\t').expect("имя, табуляция, причина"))
        .collect();
    assert_eq!(listed.len(), LISTED.lines().count(), "имя названо дважды");

    for name in &covered {
        assert!(all.contains(*name), "намерение зовёт неизвестное: {name}");
    }
    let unnamed: Vec<&String> = all
        .iter()
        .filter(|name| !covered.contains(name.as_str()) && !listed.contains_key(name.as_str()))
        .collect();
    assert!(
        unnamed.is_empty(),
        "нет ни намерения, ни строки в uncovered.txt: {unnamed:?}"
    );
    for (name, reason) in &listed {
        assert!(all.contains(*name), "в списке неизвестное имя: {name}");
        assert!(!covered.contains(name), "уже сравнивается: {name}");
        let same_road = reason.strip_prefix(SAME_ROAD);
        let proved = reason.strip_prefix(PROVED);
        assert!(
            *reason == NO_PATH
                || *reason == NOT_YET
                || same_road.is_some_and(|other| covered.contains(other))
                || proved.is_some_and(|checks| checks.split(", ").all(is_a_check)),
            "{name}: причина не из списка: {reason}"
        );
    }
    println!("не сравнивается {} из {}:", listed.len(), all.len());
    println!("{LISTED}");
    assert!(
        listed.len() <= UNCOVERED_AT_MOST,
        "непокрытых стало больше: {}",
        listed.len()
    );
}

/// Есть ли в программе проверка с таким именем. Переименуют её — строку списка придётся поправить.
fn is_a_check(name: &str) -> bool {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let declared = format!("#[test]\nfn {name}()");
    ["src", "crates"]
        .into_iter()
        .any(|own| holds(&root.join(own), &declared))
}

fn holds(folder: &Path, words: &str) -> bool {
    let entries = std::fs::read_dir(folder).expect("исходники на месте");
    entries.map(|entry| entry.unwrap().path()).any(|path| {
        if path.is_dir() {
            return holds(&path, words);
        }
        let is_code = path.extension().is_some_and(|own| own == "rs");
        is_code && std::fs::read_to_string(&path).unwrap().contains(words)
    })
}
