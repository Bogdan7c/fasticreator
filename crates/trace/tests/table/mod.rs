//! Таблица событий из `docs/core/events.md`: её читают и сверка с кодом, и проверки, у которых есть настоящие записи.
#![allow(dead_code)] // Каждая проверка собирается отдельно и берёт отсюда своё.
use std::{collections::BTreeMap, path::Path};
use trace::{Id, Phase, Unit};

const NOTHING: &str = "—";

/// Одна строка таблицы.
#[derive(Debug)]
pub struct Row {
    pub level: String,
    pub kind: String,
    /// Имена чисел и их единицы по порядку.
    pub values: Vec<(String, String)>,
    pub about: Vec<String>,
    pub causes: Vec<String>,
}

pub struct Table {
    pub events: BTreeMap<String, Row>,
    /// Имена потоков и часов.
    pub owners: Vec<String>,
}

/// Что рассказала настоящая запись.
pub struct Told<'a> {
    pub name: &'a str,
    pub phase: Phase,
    pub values: Vec<(&'a str, Unit)>,
    pub about: Vec<Id>,
    pub causes: Vec<Id>,
}

fn listed(cell: &str) -> Vec<String> {
    let parts = cell.split(',').map(str::trim);
    parts
        .filter(|part| *part != NOTHING)
        .map(str::to_owned)
        .collect()
}

impl Table {
    pub fn read() -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/core/events.md");
        let text =
            std::fs::read_to_string(path).expect("таблица событий лежит в docs/core/events.md");
        let mut table = Self {
            events: BTreeMap::new(),
            owners: Vec::new(),
        };
        for line in text.lines().filter(|line| line.starts_with("| `")) {
            let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
            let name = cells[0].trim_matches('`').to_owned();
            // Имя события — слова через точку; в таблице кодов первой стоит не метка.
            let is_label = name.contains('.') && !name.contains('`');
            match cells[..] {
                [_, level, kind, values, about, causes, meaning] => {
                    assert!(!meaning.is_empty(), "{name}: что это значит?");
                    let values = listed(values).into_iter().map(|value| {
                        let pair = value.split_once(": ");
                        let (name, unit) = pair.expect("число пишется как «имя: единица»");
                        (name.to_owned(), unit.to_owned())
                    });
                    let row = Row {
                        level: level.to_owned(),
                        kind: kind.to_owned(),
                        values: values.collect(),
                        about: listed(about),
                        causes: listed(causes),
                    };
                    let earlier = table.events.insert(name.clone(), row);
                    assert!(earlier.is_none(), "{name} названа дважды");
                }
                [_, _] if is_label => table.owners.push(name),
                _ => {}
            }
        }
        table
    }

    /// Сверяет настоящую запись со своей строкой. Метки проверок в таблице не ищут.
    pub fn check(&self, told: &Told<'_>) {
        let name = told.name;
        let Some(row) = self.events.get(name) else {
            assert!(
                name.starts_with("test."),
                "{name} нет в docs/core/events.md"
            );
            return;
        };
        let kind = match told.phase {
            Phase::Instant => "событие",
            Phase::Begin | Phase::End => "отрезок",
            Phase::Counter => "счётчик",
        };
        assert_eq!(row.kind, kind, "{name}: вид");
        for (value, unit) in &told.values {
            let known = row.values.iter().find(|(name, _)| name == value);
            let known = known.unwrap_or_else(|| panic!("{name}: число {value} не описано"));
            assert_eq!(known.1, unit.name(), "{name}: единица у {value}");
        }
        for (ids, known, what) in [
            (&told.about, &row.about, "о чём"),
            (&told.causes, &row.causes, "из-за чего"),
        ] {
            for id in ids {
                assert!(
                    known.contains(&id.kind().to_owned()),
                    "{name}: {what} — {id}"
                );
            }
        }
    }
}
