//! Команда, записанная языком и прочитанная обратно, остаётся той же командой и даёт тот же документ.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, run};
use operations::{Operation, record};
use protocol::Command;

#[test]
fn every_operation_survives_the_way_there_and_back() {
    let demo = Demo::new();
    let mut lost = Vec::new();
    for operation in Operation::all() {
        let first = run(&demo.project, &[demo.example(operation)]).unwrap();
        // Через текст, как в журнале: значение обязано пережить и запись числа.
        let written = serde_json::to_string(&record(&first.commands)).unwrap();
        let read: Vec<Command> = serde_json::from_str(&written).unwrap();
        assert_eq!(
            read[0].op, operation.name,
            "команда записалась под чужим именем"
        );
        match run(&demo.project, &read) {
            Ok(second) => {
                if second.commands != first.commands {
                    lost.push(format!(
                        "{}: команда стала другой\n{written}",
                        operation.name
                    ));
                } else if second.document != first.document {
                    lost.push(format!("{}: документ стал другим", operation.name));
                } else if record(&second.commands) != read {
                    lost.push(format!("{}: запись стала другой", operation.name));
                }
            }
            Err(refusal) => lost.push(format!("{}: {refusal:?}\n{written}", operation.name)),
        }
    }
    assert!(lost.is_empty(), "{}", lost.join("\n"));
}

/// Демо собрано одним пакетом. Записанные из него команды собирают тот же проект без единой ссылки на созданное.
#[test]
fn a_recorded_package_builds_the_same_project() {
    let first = Demo::package();
    let written = record(&first.commands);
    let text = serde_json::to_string(&written).unwrap();
    assert!(!text.contains("$created"), "в журнал попала ссылка");
    let again = run(&Demo::empty(), &written).unwrap();
    assert_eq!(again.commands, first.commands);
    assert!(again.document == first.document);
}
