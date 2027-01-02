//! Обязательные проверки не выпадают молча. Убранный из прогона шаг или удалённый сторож выглядит зелёным прогоном, поэтому
//! названы поимённо: что зовёт полная проверка, что гоняет CI и какие тесты держат обещания блока «одно ядро».

use super::Problem;
use anyhow::{Context, Result};
use std::{fs, path::Path};

/// Где искать: весь файл или тело одной функции.
enum Within {
    File,
    Function(&'static str),
}

struct Required {
    file: &'static str,
    within: Within,
    /// Что там обязано стоять.
    text: &'static str,
}

const fn step(function: &'static str, text: &'static str) -> Required {
    Required {
        file: "xtask/src/check.rs",
        within: Within::Function(function),
        text,
    }
}

const fn job(text: &'static str) -> Required {
    Required {
        file: ".github/workflows/checks.yml",
        within: Within::File,
        text,
    }
}

const fn guard(file: &'static str, text: &'static str) -> Required {
    Required {
        file,
        within: Within::File,
        text,
    }
}

const fn meddling(text: &'static str) -> Required {
    guard("src/session/works/tests/meddling.rs", text)
}

/// Обход управлений окна: каждое нажатие сверяют с адресом, числом и исходом.
const fn walk(text: &'static str) -> Required {
    guard("src/app/equivalence_tests/controls/rules.rs", text)
}

const fn fallen(text: &'static str) -> Required {
    guard("src/session/works/tests/meddling/fallen.rs", text)
}

const REQUIRED: &[Required] = &[
    step("whole", "static_checks(root)?;"),
    step("whole", "selftest::run(root)?;"),
    step("whole", "language::run(root, Purpose::Compare)?;"),
    step("whole", "budgets_tool(root)?;"),
    step("whole", "every_fault(root)?;"),
    step("whole", "\"clippy\""),
    step("whole", "suites::run(root"),
    step("static_checks", "source_rules(root)"),
    step("static_checks", "inventory(root)"),
    step("source_rules", "\"fmt\""),
    step("source_rules", "architecture_rules(root)"),
    job("run: cargo xtask check --fast"),
    job("run: cargo xtask selftest"),
    job("cargo xtask check --profile ci-linux"),
    job("run: cargo xtask check --profile portable"),
    job("run: cargo xtask check --profile mobile"),
    // Вид окна меняют — программа не замечает.
    guard(
        "src/app/equivalence_tests/ux.rs",
        "fn a_hidden_inspector_does_not_break_the_program()",
    ),
    guard(
        "src/app/equivalence_tests/ux.rs",
        "fn renamed_menu_rows_do_not_break_the_program()",
    ),
    guard(
        "src/app/equivalence_tests/ux.rs",
        "fn a_renamed_button_does_not_break_the_program()",
    ),
    // Новая команда без сравнения путей обязана быть названа.
    guard(
        "src/app/equivalence_tests/coverage.rs",
        "fn what_is_not_compared_is_named_and_only_shrinks()",
    ),
    guard("src/app/equivalence_tests/mod.rs", "mod compare_tests;"),
    guard("src/app/equivalence_tests/mod.rs", "mod process;"),
    guard(
        "src/app/equivalence_tests/controls/mod.rs",
        "fn the_walk_keeps_every_rule()",
    ),
    walk("fn a_control_proves_itself()"),
    walk("fn the_second_of_the_same_is_no_worse()"),
    walk("fn a_press_is_done_once()"),
    walk("fn a_press_is_about_what_the_control_stands_on()"),
    walk("fn a_refusal_is_told()"),
    walk("fn the_walk_falls_nowhere()"),
    walk("fn the_same_button_of_another_track_takes_its_own()"),
    // Мир меняется посреди работы каждой службы реестра.
    meddling("fn every_service_says_how_a_hand_decides_the_same()"),
    meddling("fn a_newer_edit_of_the_same_thing_wins()"),
    meddling("fn an_edit_beside_is_kept_and_does_no_harm()"),
    meddling("fn what_was_undone_does_not_come_back()"),
    meddling("fn another_variant_is_left_alone()"),
    meddling("fn another_project_is_left_alone()"),
    meddling("fn a_swapped_file_stays_as_it_was_put()"),
    meddling("fn a_removed_file_does_not_hang_the_work()"),
    meddling("fn a_file_the_project_has_taken_is_not_touched()"),
    meddling("fn a_right_taken_back_ends_the_work()"),
    meddling("fn a_stopped_work_leaves_nothing()"),
    meddling("fn edits_without_a_pause_only_put_the_work_off()"),
    meddling("fn a_repeated_work_can_be_stopped_at_any_moment()"),
    meddling("mod fallen;"),
    fallen("fn a_fallen_worker_is_told_and_forgotten()"),
    fallen("fn a_worker_fallen_over_its_own_work_is_forgotten_too()"),
];

pub fn check(root: &Path, problems: &mut Vec<Problem>) -> Result<()> {
    for required in REQUIRED {
        let Required { file, within, text } = required;
        let read = fs::read_to_string(root.join(file));
        let source = read.with_context(|| format!("не читается {file}"))?;
        let (place, part) = match within {
            Within::File => ((*file).to_owned(), Some(source.as_str())),
            Within::Function(name) => (format!("{file}, fn {name}"), body(&source, name)),
        };
        // Закомментированная строка шагом не считается.
        let is_there = part.is_some_and(|part| {
            let mut lines = part.lines().map(str::trim_start);
            lines.any(|line| {
                !line.starts_with("//") && !line.starts_with('#') && line.contains(text)
            })
        });
        if !is_there {
            problems.push(Problem {
                rule: "mandatory",
                message: format!(
                    "{place}: пропала обязательная проверка `{text}`. Переехала — поправьте список в \
                     tests/architecture/mandatory.rs; убрана — это решение владельца"
                ),
            });
        }
    }
    Ok(())
}

/// Тело функции верхнего уровня: от её имени до закрывающей скобки в начале строки.
fn body<'a>(source: &'a str, name: &str) -> Option<&'a str> {
    let head = format!("fn {name}(");
    let from = source.find(&head)?;
    let rest = &source[from..];
    rest.find("\n}").map(|end| &rest[..end])
}
