//! Таблица событий в документе и метки в коде — одно и то же. Код читается как текст: метки крейтов закрыты, и журнал
//! этого крейта о них не знает.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod table;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use table::Table;

/// Метка, как она объявлена в коде.
#[derive(Debug, PartialEq)]
struct Declared {
    level: String,
    values: Vec<String>,
}

#[derive(Default)]
struct Code {
    events: BTreeMap<String, Declared>,
    owners: Vec<String>,
}

/// Файлы программы. Проверки, примеры и инструменты заводят свои метки и в таблицу не идут.
fn sources() -> Vec<PathBuf> {
    fn walk(folder: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                // `tests` и `black_box_tests` — одни проверки.
                if !name.ends_with("tests") {
                    walk(&path, found);
                }
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                found.push(path);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    walk(&root.join("src"), &mut found);
    for entry in std::fs::read_dir(root.join("crates")).unwrap() {
        let sources = entry.unwrap().path().join("src");
        if sources.is_dir() {
            walk(&sources, &mut found);
        }
    }
    found
}

/// Строки в кавычках по порядку.
fn quoted(text: &str) -> Vec<String> {
    text.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// `Level::FrameSnapshot` в записи называется `frame_snapshot`.
fn level_of(declaration: &str) -> String {
    let (_, rest) = declaration
        .split_once("Level::")
        .expect("у метки есть уровень");
    let name: String = rest
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    let mut words = String::new();
    for letter in name.chars() {
        if letter.is_ascii_uppercase() && !words.is_empty() {
            words.push('_');
        }
        words.push(letter.to_ascii_lowercase());
    }
    words
}

fn declared() -> Code {
    let mut code = Code::default();
    for path in sources() {
        let text = std::fs::read_to_string(&path).unwrap();
        // Проверки в самом файле стоят последними.
        let text = text.split("#[cfg(test)]\n#[allow").next().unwrap();
        let text = text.split("#[cfg(test)]\nmod ").next().unwrap();
        for (start, _) in text.match_indices("static ") {
            let line = text[..start].rfind('\n').map_or(0, |end| end + 1);
            let declaration = text[start..].split(';').next().unwrap();
            // Пример в комментарии и срок жизни `'static` — не объявления.
            let is_other = text[line..start].contains(['/', '\'']);
            if is_other || !declaration.contains(": Label") {
                continue;
            }
            let mut words = quoted(declaration).into_iter();
            let name = words.next().expect("у метки есть имя");
            if declaration.contains("Label::thread(") {
                code.owners.push(name);
                continue;
            }
            let label = Declared {
                level: level_of(declaration),
                values: words.collect(),
            };
            let earlier = code.events.insert(name.clone(), label);
            assert!(earlier.is_none(), "{name} объявлена дважды");
        }
    }
    code
}

#[test]
fn every_label_has_its_row_and_every_row_its_label() {
    let mut code = declared();
    let table = Table::read();
    // Часы видеокарты названы меткой, но событием не бывают.
    let clocks: Vec<String> = code
        .events
        .extract_if(.., |name, _| table.owners.contains(name))
        .map(|(name, _)| name)
        .collect();
    code.owners.extend(clocks);
    code.owners.sort_unstable();
    let mut owners = table.owners.clone();
    owners.sort_unstable();
    assert_eq!(code.owners, owners);

    let documented = table.events.iter().map(|(name, row)| {
        let label = Declared {
            level: row.level.clone(),
            values: row.values.iter().map(|(name, _)| name.clone()).collect(),
        };
        (name.clone(), label)
    });
    let documented: BTreeMap<String, Declared> = documented.collect();
    for name in code.events.keys() {
        assert!(
            documented.contains_key(name),
            "{name} нет в docs/core/events.md"
        );
    }
    for (name, row) in &documented {
        let label = code.events.get(name);
        assert_eq!(label, Some(row), "{name}: в коде и в документе разное");
    }
}

/// Опечатка в единице, виде или номере не должна пройти: ею меряли бы не то.
#[test]
fn the_table_uses_only_known_words() {
    let units: Vec<&str> = trace::Unit::ALL.iter().map(|unit| unit.name()).collect();
    let ids = [
        "operation",
        "revision",
        "variant",
        "plan",
        "frame",
        "job",
        "submission",
        "event",
    ];
    for (name, row) in Table::read().events {
        assert!(
            ["событие", "отрезок", "счётчик"].contains(&row.kind.as_str()),
            "{name}"
        );
        for (value, unit) in &row.values {
            assert!(units.contains(&unit.as_str()), "{name}: {value}: {unit}");
        }
        for id in row.about.iter().chain(&row.causes) {
            assert!(ids.contains(&id.as_str()), "{name}: {id}");
        }
    }
}
