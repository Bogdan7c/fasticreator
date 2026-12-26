//! Кто кого называет: пути `crate::`, `super::`, `self::` и имена внешних крейтов в рабочем коде.
//! Макросы разбираются как обычные лексемы, поэтому пути внутри `matches!` и `format!` тоже видны.

use super::{lexer::Tree, source::SourceFile};
use std::collections::BTreeSet;

/// Упоминание модуля программы: путь от корня крейта и строка.
pub struct ModuleRef {
    pub path: Vec<String>,
    pub line: u32,
}

/// Упоминание внешнего крейта.
pub struct CrateRef {
    pub name: String,
    pub line: u32,
}

#[derive(Default)]
pub struct References {
    pub modules: Vec<ModuleRef>,
    pub crates: Vec<CrateRef>,
    /// Строки, где корень программы взят целиком: `use crate::*`, `use super::super as root`.
    /// Дальше модули зовутся без `crate::`, и по именам их уже не выследить.
    pub root_imports: Vec<u32>,
}

/// Ссылки файла. Крейты ищутся только из списка `watched`: остальные имена неотличимы от локальных.
pub fn references(file: &SourceFile, watched: &[&str]) -> References {
    let mut local = BTreeSet::new();
    local_names(&file.trees, &file.module, &mut local);
    let mut walker = Walker {
        watched,
        local,
        found: References::default(),
    };
    walker.walk(&file.trees, &file.module);
    walker.found
}

/// Один путь: сегменты и строка первого из них.
struct Path {
    segments: Vec<String>,
    line: u32,
    alias: Option<String>,
}

/// Имена, которые в этом файле значат своё, а не одноимённый крейт: `mod physics;`, `use crate::model::physics`.
fn local_names(trees: &[Tree], module: &[String], names: &mut BTreeSet<String>) {
    for (at, tree) in trees.iter().enumerate() {
        if tree.is_ident("mod") {
            names.extend(trees.get(at + 1).and_then(Tree::ident).map(str::to_owned));
        }
        if tree.is_ident("use") {
            for path in use_paths(&trees[at + 1..]).0 {
                let root = path.segments.first().map_or("", String::as_str);
                if matches!(root, "crate" | "super" | "self") {
                    let imported = resolve(&path.segments, module);
                    let leaf = imported.iter().rev().find(|segment| *segment != "self");
                    names.extend(path.alias.or_else(|| leaf.cloned()));
                }
            }
        }
        if let Tree::Group { trees, .. } = tree {
            local_names(trees, module, names);
        }
    }
}

/// Раскрывает дерево `use` до `;`. Возвращает пути и сколько лексем занято.
fn use_paths(trees: &[Tree]) -> (Vec<Path>, usize) {
    let end = trees
        .iter()
        .position(|tree| tree.is_punct(";"))
        .unwrap_or(trees.len());
    let mut paths = Vec::new();
    expand(&trees[..end], &[], 0, &mut paths);
    (paths, end)
}

fn expand(trees: &[Tree], prefix: &[String], line: u32, paths: &mut Vec<Path>) {
    let mut segments = prefix.to_vec();
    let mut line = line;
    let mut at = 0;
    while at < trees.len() {
        match &trees[at] {
            Tree::Ident { name, .. } if name == "as" => {
                let alias = trees.get(at + 1).and_then(Tree::ident).map(str::to_owned);
                paths.push(Path {
                    segments,
                    line,
                    alias,
                });
                return;
            }
            Tree::Ident { name, line: here } => {
                if segments.is_empty() {
                    line = *here;
                }
                segments.push(name.clone());
            }
            Tree::Punct { text: "*" } => segments.push("*".to_owned()),
            Tree::Group { open: '{', trees } => {
                for branch in trees.split(|tree| tree.is_punct(",")) {
                    if !branch.is_empty() {
                        expand(branch, &segments, line, paths);
                    }
                }
                return;
            }
            _ => {}
        }
        at += 1;
    }
    if !segments.is_empty() {
        paths.push(Path {
            segments,
            line,
            alias: None,
        });
    }
}

/// Путь от корня крейта для пути, начатого с `crate`, `super` или `self`.
fn resolve(segments: &[String], module: &[String]) -> Vec<String> {
    let mut base = module.to_vec();
    let mut rest = segments;
    match rest.first().map(String::as_str) {
        Some("crate") => {
            base.clear();
            rest = &rest[1..];
        }
        Some("self") => rest = &rest[1..],
        Some("super") => {
            while rest.first().is_some_and(|segment| segment == "super") {
                base.pop();
                rest = &rest[1..];
            }
        }
        _ => base.clear(),
    }
    base.extend_from_slice(rest);
    base
}

struct Walker<'a> {
    watched: &'a [&'a str],
    local: BTreeSet<String>,
    found: References,
}

impl Walker<'_> {
    fn walk(&mut self, trees: &[Tree], module: &[String]) {
        let mut at = 0;
        while at < trees.len() {
            let tree = &trees[at];
            if tree.is_ident("use") {
                let (paths, taken) = use_paths(&trees[at + 1..]);
                for path in paths {
                    self.note(&path, module);
                }
                at += taken + 1;
                continue;
            }
            if tree.is_ident("extern")
                && trees.get(at + 1).is_some_and(|next| next.is_ident("crate"))
                && let Some(Tree::Ident { name, line }) = trees.get(at + 2)
                && name == "self"
            {
                self.found.root_imports.push(*line);
            }
            // Встроенный модуль сдвигает отсчёт `super::`.
            if tree.is_ident("mod")
                && let Some(name) = trees.get(at + 1).and_then(Tree::ident)
                && let Some(inner) = trees.get(at + 2).and_then(|next| next.group('{'))
            {
                let mut deeper = module.to_vec();
                deeper.push(name.to_owned());
                self.walk(inner, &deeper);
                at += 3;
                continue;
            }
            match tree {
                Tree::Group { trees, .. } => self.walk(trees, module),
                Tree::Ident { line, .. } if starts_path(trees, at) => {
                    let mut segments = Vec::new();
                    while let Some(name) = trees.get(at).and_then(Tree::ident) {
                        segments.push(name.to_owned());
                        if !trees.get(at + 1).is_some_and(|next| next.is_punct("::")) {
                            break;
                        }
                        at += 2;
                    }
                    let path = Path {
                        segments,
                        line: *line,
                        alias: None,
                    };
                    self.note(&path, module);
                }
                _ => {}
            }
            at += 1;
        }
    }

    fn note(&mut self, path: &Path, module: &[String]) {
        let Some(root) = path.segments.first() else {
            return;
        };
        if matches!(root.as_str(), "crate" | "super" | "self") {
            // `pub(crate)` и `self.поле` — не путь, а `use crate as root` — путь из одного слова.
            if path.segments.len() == 1 && path.alias.is_none() {
                return;
            }
            let resolved = resolve(&path.segments, module);
            match resolved.first().map(String::as_str) {
                None | Some("*" | "self") => self.found.root_imports.push(path.line),
                Some(_) => self.found.modules.push(ModuleRef {
                    path: resolved,
                    line: path.line,
                }),
            }
        } else if self.watched.contains(&root.as_str()) && !self.local.contains(root) {
            self.found.crates.push(CrateRef {
                name: root.clone(),
                line: path.line,
            });
        }
    }
}

/// Имя начинает путь, если перед ним нет `::` от другого имени и за ним есть `::`.
fn starts_path(trees: &[Tree], at: usize) -> bool {
    let followed = trees.get(at + 1).is_some_and(|next| next.is_punct("::"));
    let continued = at >= 2 && trees[at - 1].is_punct("::") && trees[at - 2].ident().is_some();
    followed && !continued
}
