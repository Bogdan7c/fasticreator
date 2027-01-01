//! Забытое после отладки: временную задержку или печать помечают словом и обязаны убрать до коммита. Такая строка ничего не ломает, поэтому сама себя
//! не выдаёт: одна задержка в общем стенде целый день раскачивала чужие проверки.

use super::{Problem, crates::Workspace, ignored::every_rust_file, source::relative};
use anyhow::{Context, Result};
use std::fs;

/// Слова, которыми помечают временное. Ищутся только в комментарии и только заглавными: в обычной речи так не пишут.
const MARKS: &[&str] = &["ПРОБА", "ОТЛАДКА", "УБРАТЬ", "DEBUG", "REMOVEME"];
/// Печать, которую Rust сам называет временной.
const PRINT: &str = "dbg";

pub fn check(workspace: &Workspace, problems: &mut Vec<Problem>) -> Result<()> {
    for file in every_rust_file(workspace)? {
        let text =
            fs::read_to_string(&file).with_context(|| format!("не читается {}", file.display()))?;
        for (at, line) in text.lines().enumerate() {
            if let Some(mark) = leftover(line) {
                let path = relative(&workspace.root, &file);
                problems.push(Problem {
                    rule: "leftover",
                    message: format!("{path}:{}: забытое после отладки: {mark}", at + 1),
                });
            }
        }
    }
    Ok(())
}

fn leftover(line: &str) -> Option<&'static str> {
    let (code, comment) = line.split_once("//").unwrap_or((line, ""));
    let called = code.split_once(PRINT).is_some_and(|(before, after)| {
        let is_whole = !before.ends_with(|last: char| last.is_alphanumeric() || last == '_');
        is_whole && after.starts_with("!(")
    });
    if called {
        return Some(PRINT);
    }
    let mut words = comment.split(|own: char| !own.is_alphanumeric());
    words.find_map(|word| MARKS.iter().copied().find(|mark| *mark == word))
}
