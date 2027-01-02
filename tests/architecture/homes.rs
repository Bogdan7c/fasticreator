//! Программа, которую проверка запускает отдельным процессом, живёт в папках проверки. Настоящие общие для всей машины: живой редактор человека нашёл бы там копию, которую
//! оставила проверка, и предложил бы её открыть. Так однажды и вышло.
//!
//! Личные места называет ей одно место, `engine::test_program::lives_in`. Забыть одну переменную из шести, собирая их у себя, легко, а заметит это только человек.

use super::{Problem, crates::Workspace, ignored::every_rust_file, source::relative};
use anyhow::{Context, Result};
use std::fs;

const RULE: &str = "homes";
/// Само правило: эти слова оно называет, а программ не запускает.
const ITS_OWN: &str = "tests/architecture/homes.rs";
/// Так получают программу, чтобы её запустить: саму или собственную проверку ещё раз.
const PROGRAM: &str = "test_program::editor(";
const ITSELF: &str = "env::current_exe()";
const SETTLED: &str = "test_program::lives_in(";

pub fn check(workspace: &Workspace, problems: &mut Vec<Problem>) -> Result<()> {
    for file in every_rust_file(workspace)? {
        let path = relative(&workspace.root, &file);
        if path == ITS_OWN {
            continue;
        }
        let text =
            fs::read_to_string(&file).with_context(|| format!("не читается {}", file.display()))?;
        if is_homeless(&path, &text) {
            problems.push(Problem {
                rule: RULE,
                message: format!("{path}: запускает программу и не селит её в папке проверки: нужен engine::{SETTLED}…)"),
            });
        }
    }
    Ok(())
}

/// Крейты запускают и сами себя, но о личных папках знает только программа.
fn is_homeless(path: &str, text: &str) -> bool {
    let is_program = path.starts_with("src/") || path.starts_with("tests/");
    let starts = text.contains(PROGRAM) || is_program && relaunches(text);
    starts && !text.contains(SETTLED)
}

/// Запускают ли здесь собственную программу проверок ещё раз, а не просто спрашивают, где она лежит.
fn relaunches(text: &str) -> bool {
    let mut places = text.match_indices(ITSELF);
    places.any(|(at, _)| {
        let before = text[..at].trim_end_matches("std::");
        before.ends_with("Command::new(") || before.ends_with(".arg(")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_without_a_home_is_found() {
        let program = "Command::new(engine::test_program::editor(program, tree))";
        assert!(is_homeless("tests/new.rs", program));
        let itself = "let mut window = Command::new(std::env::current_exe().unwrap());";
        assert!(is_homeless("src/app/new_tests.rs", itself));
        let settled = format!("{program} engine::test_program::lives_in(&mut command, home);");
        assert!(!is_homeless("tests/new.rs", &settled));
        // Узнать, где лежит программа, — не запустить её.
        let asks = "let own = std::env::current_exe().unwrap();";
        assert!(!is_homeless("tests/serve_sdk.rs", asks));
        assert!(!is_homeless("crates/media-engine/src/killed.rs", itself));
    }
}
