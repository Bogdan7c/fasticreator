//! Ко всему, от чего зависит работа человека, ходят через одну дверь: `document::disk`. Полный перебор сбоев (`every_fault`) ломает каждое обращение к диску по очереди, но только то,
//! которое видит. Обращение мимо двери он не сломает никогда, и проверка молча перестала бы быть полной.

use super::{Problem, crates::Workspace, ignored::every_rust_file, source::relative};
use anyhow::{Context, Result};
use std::fs;

const RULE: &str = "disk";

/// Где живёт работа человека: файл проекта, копии, замки и записки о них.
const WATCHED: [&str; 7] = [
    "src/session/project/",
    "src/session/project.rs",
    "src/ending/last_save.rs",
    "crates/document/src/project_file/",
    "crates/document/src/atomic_file/",
    "crates/document/src/atomic_file.rs",
    "crates/document/src/file_lock.rs",
];

/// Чем ходят мимо двери.
const AROUND: [&str; 21] = [
    "fs::read(",
    "fs::read_to_string(",
    "fs::write(",
    "fs::copy(",
    "fs::hard_link(",
    "fs::metadata(",
    "fs::symlink_metadata(",
    "fs::read_dir(",
    "fs::create_dir(",
    "fs::create_dir_all(",
    "fs::remove_file(",
    "fs::remove_dir(",
    "fs::remove_dir_all(",
    "fs::rename(",
    "fs::exists(",
    "fs::canonicalize(",
    "fs::File::",
    ".exists()",
    ".try_exists()",
    ".canonicalize()",
    ".symlink_metadata()",
];

pub fn check(workspace: &Workspace, problems: &mut Vec<Problem>) -> Result<()> {
    for file in every_rust_file(workspace)? {
        let path = relative(&workspace.root, &file);
        if !is_watched(&path) {
            continue;
        }
        let text =
            fs::read_to_string(&file).with_context(|| format!("не читается {}", file.display()))?;
        for (line, way) in ways_around(&text) {
            problems.push(Problem {
                rule: RULE,
                message: format!(
                    "{path}:{line}: «{way}» идёт к диску мимо двери: нужна функция из document::disk, иначе перебор сбоев этого обращения не увидит"
                ),
            });
        }
    }
    Ok(())
}

/// Проверкам дверь не нужна: они и есть те, кто ломает.
fn is_watched(path: &str) -> bool {
    let is_test = path.split('/').any(|part| {
        let name = part.trim_end_matches(".rs");
        name == "tests" || name.ends_with("_tests") || ["trial", "slow_file"].contains(&name)
    });
    !is_test && WATCHED.iter().any(|watched| path.starts_with(watched))
}

fn ways_around(text: &str) -> Vec<(usize, &'static str)> {
    let own = text
        .split("\n#[cfg(test)]\nmod tests {")
        .next()
        .unwrap_or_default();
    let mut found = Vec::new();
    for (number, line) in own.lines().enumerate() {
        let code = line.split("//").next().unwrap_or_default();
        for way in AROUND {
            // `disk::File::open`, `rustix::fs::…` и путь модуля `disk::fs` — не то.
            let is_here = code.match_indices(way).any(|(at, _)| {
                let before = &code[..at];
                // У метода слева стоит имя, и это он и есть.
                way.starts_with('.')
                    || !before.ends_with("rustix::")
                        && !before.ends_with(|sign: char| sign.is_alphanumeric())
            });
            if is_here {
                found.push((number + 1, way));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_around_the_door_is_found() {
        let found = |text: &str| ways_around(text).len();
        assert_eq!(found("let text = std::fs::read(path)?;"), 1);
        assert_eq!(found("if path.exists() {"), 1);
        assert_eq!(found("let file = fs::File::open(path)?;"), 1);
        assert_eq!(found("let text = disk::read(path)?;"), 0);
        assert_eq!(found("// раньше было fs::read(path)"), 0);
        assert_eq!(found("let kind = rustix::fs::statfs(path);"), 0);
        let tested = "fn a() {}\n#[cfg(test)]\nmod tests {\n    fs::write(path, []).unwrap();\n}";
        assert_eq!(found(tested), 0);
    }

    #[test]
    fn the_checks_themselves_are_free() {
        assert!(is_watched("src/session/project/places/notes.rs"));
        assert!(is_watched("crates/document/src/file_lock.rs"));
        assert!(!is_watched("src/session/project/tests/lines.rs"));
        assert!(!is_watched("src/session/project/trial.rs"));
        assert!(!is_watched("src/shelves/home.rs"));
    }
}
