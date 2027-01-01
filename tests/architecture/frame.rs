//! Кадр окна: каждый его шаг назван в `docs/core/pump.md`, и рядом сказано, почему он в кадре.
//!
//! Окно сворачивают, и кадров у него нет. Работа, которую двигает кадр, встала бы молча, и никакой тест окна этого не заметит: в нём кадры идут всегда. Поэтому новый
//! шаг сперва объясняют, а ушедший вычёркивают.

use super::{Problem, lexer::Tree, source::SourceFile};
use anyhow::{Context, Result};
use std::{collections::BTreeSet, fs, path::Path};

const RULE: &str = "frame";
const LIST: &str = "docs/core/pump.md";
const WINDOW: &str = "src/app/mod.rs";
const FRAME: &str = "compose_content";

pub fn check(root: &Path, program: &[SourceFile], problems: &mut Vec<Problem>) -> Result<()> {
    let list = fs::read_to_string(root.join(LIST))
        .with_context(|| format!("{LIST}: здесь названы шаги кадра"))?;
    let window = program.iter().find(|file| file.path == WINDOW);
    let steps = window
        .and_then(|file| body_of(&file.trees, FRAME))
        .map(|body| {
            let mut steps = BTreeSet::new();
            own_calls(body, &mut steps);
            steps
        })
        .with_context(|| format!("{WINDOW}: нет {FRAME}"))?;
    let messages = compare(&steps, &named_in(&list));
    problems.extend(messages.into_iter().map(|message| Problem {
        rule: RULE,
        message,
    }));
    Ok(())
}

/// Чего нет в списке и чего больше нет в кадре.
fn compare(steps: &BTreeSet<String>, named: &BTreeSet<String>) -> Vec<String> {
    let new = steps.difference(named).map(|step| {
        format!(
            "{WINDOW}: {FRAME} зовёт `{step}`, а в {LIST} его нет. Окно могут свернуть: работу отдайте службе, а остальному впишите причину"
        )
    });
    let gone = named
        .difference(steps)
        .map(|step| format!("{LIST}: `{step}` из кадра уже ушёл, уберите строку"));
    new.chain(gone).collect()
}

/// Имена в первом столбце таблиц.
fn named_in(list: &str) -> BTreeSet<String> {
    let rows = list.lines().filter_map(|line| line.strip_prefix("| `"));
    let cells = rows.filter_map(|row| row.split(" | ").next());
    let names = cells.flat_map(|cell| cell.split(',').map(|name| name.trim().trim_matches('`')));
    names.map(str::to_owned).collect()
}

/// Тело функции с таким именем, на какой бы глубине она ни лежала.
fn body_of<'a>(trees: &'a [Tree], name: &str) -> Option<&'a [Tree]> {
    for (at, tree) in trees.iter().enumerate() {
        if tree.is_ident("fn") && trees.get(at + 1).is_some_and(|own| own.is_ident(name)) {
            return trees[at + 2..].iter().find_map(|tree| tree.group('{'));
        }
        if let Tree::Group { trees, .. } = tree
            && let Some(body) = body_of(trees, name)
        {
            return Some(body);
        }
    }
    None
}

/// Методы самого окна: `self.имя(…)`. То, что зовут у его полей, — их дело.
fn own_calls(trees: &[Tree], found: &mut BTreeSet<String>) {
    for own in trees.windows(4) {
        let [who, dot, name, arguments] = own else {
            continue;
        };
        if who.is_ident("self")
            && dot.is_punct(".")
            && arguments.group('(').is_some()
            && let Some(name) = name.ident()
        {
            found.insert(name.to_owned());
        }
    }
    for tree in trees {
        if let Tree::Group { trees, .. } = tree {
            own_calls(trees, found);
        }
    }
}

/// Правило ловит то, ради чего его завели.
#[cfg(test)]
mod tests {
    use super::{super::lexer::lex, body_of, compare, named_in, own_calls};
    use std::collections::BTreeSet;

    #[test]
    fn a_new_step_needs_a_row_and_a_row_needs_its_step() {
        let window = "impl EditorApp { fn other(&self) { self.hides(); }
            fn compose_content(&mut self) { self.follow(1); if self.is_busy { self.state.rest(); self.show(); } } }";
        let trees = lex(window).unwrap();
        let mut steps = BTreeSet::new();
        own_calls(body_of(&trees, "compose_content").unwrap(), &mut steps);
        assert!(steps.iter().eq(["follow", "show"]));

        let list =
            |rows: &str| named_in(&format!("# Кадр\n\n| Шаг | Что |\n| --- | --- |\n{rows}"));
        assert!(compare(&steps, &list("| `follow`, `show` | `self` |\n")).is_empty());
        let told = compare(&steps, &list("| `follow` | `show` |\n| `gone` | нет |\n"));
        assert_eq!(told.len(), 2);
        assert!(told[0].contains("`show`") && told[1].contains("`gone`"));
    }
}
