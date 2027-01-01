//! Выключенные тесты. `tests/ignored.txt` перечисляет каждый с причиной: выключить тест или вернуть его
//! можно только заметной в коммите правкой списка.

use super::{Problem, crates::Workspace, lexer::Tree, lexer::lex, source::relative};
use anyhow::{Context, Result};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub const LIST: &str = "tests/ignored.txt";

/// Где у корневого пакета лежит код: остальные папки репозитория — не его.
const ROOT_FOLDERS: &[&str] = &["src", "tests", "examples", "benches"];

/// `файл::модуль::тест` и причина.
type Ignored = BTreeMap<String, String>;

pub fn check(root: &Path, workspace: &Workspace, problems: &mut Vec<Problem>) -> Result<()> {
    let found = collect(workspace, problems)?;
    let text =
        fs::read_to_string(root.join(LIST)).with_context(|| format!("не читается {LIST}"))?;
    let mut listed = Ignored::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.split_once(" | ") {
            Some((test, reason)) => {
                if listed.insert(test.to_owned(), reason.to_owned()).is_some() {
                    problems.push(problem(format!("в {LIST} тест {test} записан дважды")));
                }
            }
            None => problems.push(problem(format!("в {LIST} строка без причины: {line}"))),
        }
    }
    for (test, reason) in &found {
        match listed.remove(test) {
            None => problems.push(problem(format!(
                "новый выключенный тест: {test} ({reason}). Включите его или впишите в {LIST}"
            ))),
            Some(written) if written != *reason => problems.push(problem(format!(
                "у теста {test} сменилась причина: в {LIST} «{written}», в коде «{reason}»"
            ))),
            Some(_) => {}
        }
    }
    for test in listed.keys() {
        problems.push(problem(format!(
            "список устарел: выключенного теста {test} больше нет — удалите строку из {LIST}. \
             Если тест удалён, а не включён, это надо объяснить"
        )));
    }
    Ok(())
}

/// Весь код репозитория: и рабочий, и проверки.
pub(super) fn every_rust_file(workspace: &Workspace) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for member in &workspace.members {
        if member.folder == workspace.root {
            for folder in ROOT_FOLDERS {
                rust_files(&member.folder.join(folder), &mut files)?;
            }
        } else {
            rust_files(&member.folder, &mut files)?;
        }
    }
    files.sort();
    Ok(files)
}

/// Все выключенные тесты репозитория в виде строк списка.
fn collect(workspace: &Workspace, problems: &mut Vec<Problem>) -> Result<Ignored> {
    let files = every_rust_file(workspace)?;
    let mut found = Ignored::new();
    for file in files {
        let text =
            fs::read_to_string(&file).with_context(|| format!("не читается {}", file.display()))?;
        let trees = lex(&text).with_context(|| format!("не разбирается {}", file.display()))?;
        visit(
            &trees,
            &relative(&workspace.root, &file),
            &mut found,
            problems,
        );
    }
    Ok(found)
}

fn rust_files(folder: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    if !folder.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        if path.is_dir() {
            let is_output = name.is_some_and(|name| name == "target" || name.starts_with('.'));
            if !is_output {
                rust_files(&path, files)?;
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

fn visit(trees: &[Tree], scope: &str, found: &mut Ignored, problems: &mut Vec<Problem>) {
    for (at, tree) in trees.iter().enumerate() {
        if let Tree::Group { open, trees: inner } = tree {
            let module = (*open == '{' && at >= 2 && trees[at - 2].is_ident("mod"))
                .then(|| trees[at - 1].ident())
                .flatten();
            match module {
                Some(name) => visit(inner, &format!("{scope}::{name}"), found, problems),
                None => visit(inner, scope, found, problems),
            }
            continue;
        }
        if !tree.is_punct("#") {
            continue;
        }
        let Some(reason) = trees
            .get(at + 1)
            .and_then(|next| next.group('['))
            .and_then(ignore_reason)
        else {
            continue;
        };
        let test = format!("{scope}::{}", function_name(&trees[at..]));
        if reason.is_empty() {
            problems.push(problem(format!(
                "тест {test} выключен без причины: пишите `#[ignore = \"почему\"]`"
            )));
        }
        found.insert(test, reason);
    }
}

/// Имя функции под атрибутом; у теста из макроса это переменная макроса, например `$name`.
fn function_name(trees: &[Tree]) -> String {
    let after_fn = trees
        .iter()
        .position(|tree| tree.is_ident("fn"))
        .map(|at| &trees[at + 1..]);
    match after_fn {
        Some([Tree::Ident { name, .. }, ..]) => name.clone(),
        Some([dollar, Tree::Ident { name, .. }, ..]) if dollar.is_punct("$") => format!("${name}"),
        _ => "?".to_owned(),
    }
}

/// Причина из `ignore`, `ignore = "…"` или `cfg_attr(условие, ignore = "…")`; `None` — атрибут не об этом.
fn ignore_reason(content: &[Tree]) -> Option<String> {
    match content {
        [name] if name.is_ident("ignore") => Some(String::new()),
        [name, equals, Tree::Text { value }] if name.is_ident("ignore") && equals.is_punct("=") => {
            Some(value.clone())
        }
        [name, arguments] if name.is_ident("cfg_attr") => {
            let mut parts = arguments.group('(')?.split(|tree| tree.is_punct(","));
            let condition = written(parts.next()?);
            let reason = parts.find_map(ignore_reason)?;
            Some(if reason.is_empty() {
                reason
            } else {
                format!("[{condition}] {reason}")
            })
        }
        _ => None,
    }
}

/// Условие `cfg` обратно в текст.
fn written(trees: &[Tree]) -> String {
    let words: Vec<String> = trees
        .iter()
        .map(|tree| match tree {
            Tree::Ident { name, .. } => name.clone(),
            Tree::Punct { text } => (*text).to_owned(),
            Tree::Text { value } => format!("\"{value}\""),
            Tree::Literal => "…".to_owned(),
            Tree::Group { trees, .. } => format!("({})", written(trees)),
        })
        .collect();
    words.join(" ")
}

fn problem(message: String) -> Problem {
    Problem {
        rule: "ignored",
        message,
    }
}
