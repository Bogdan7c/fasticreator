//! Рабочий код программы, движка и документа: дерево модулей от корня крейта, из которого вырезано всё, что живёт
//! только в тестах, в том числе за признаком `test-support`.
//! Правила направлений и обходов смотрят на это дерево, а не на файлы на диске: файл без `mod` не часть программы.

use super::{
    crates::Workspace,
    lexer::{Tree, lex},
};
use anyhow::{Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Один файл крейта.
#[derive(Clone)]
pub struct SourceFile {
    /// Путь от корня репозитория через `/`: так он записан и в списке исключений.
    pub path: String,
    /// Путь модуля от корня крейта; у `main.rs` и `lib.rs` он пустой.
    pub module: Vec<String>,
    /// Лексемы без `#[cfg(test)]` и `#[test]`.
    pub trees: Vec<Tree>,
}

/// Признак крейта, за которым лежат средства тестов: в обычную сборку они не входят.
const TEST_SUPPORT: &str = "test-support";

const PROGRAM: &str = "src";
const DOCUMENT: &str = "crates/document/src";
const ENGINE: &str = "crates/engine/src";
/// Крейты, которые запускает разработчик, а не человек.
const TOOLS: &[&str] = &["xtask"];

/// Читает программу начиная с `src/main.rs`.
pub fn load_program(root: &Path) -> Result<Vec<SourceFile>> {
    load_crate(root, PROGRAM, "main.rs")
}

/// Читает крейт документа.
pub fn load_document(root: &Path) -> Result<Vec<SourceFile>> {
    load_crate(root, DOCUMENT, "lib.rs")
}

/// Читает крейт движка.
pub fn load_engine(root: &Path) -> Result<Vec<SourceFile>> {
    load_crate(root, ENGINE, "lib.rs")
}

/// Читает остальные крейты репозитория, какие бы ни прибавились. Инструменты проверки ([`TOOLS`]) программой не бывают.
pub fn load_the_rest(workspace: &Workspace) -> Result<Vec<SourceFile>> {
    let mut files = Vec::new();
    for member in &workspace.members {
        let folder = relative(&workspace.root, &member.folder.join("src"));
        let is_known = [PROGRAM, DOCUMENT, ENGINE].contains(&folder.as_str());
        if is_known || TOOLS.contains(&member.name.as_str()) {
            continue;
        }
        // У крейта бывает и библиотека, и программа: смотрят обе.
        for entry in ["lib.rs", "main.rs"] {
            if workspace.root.join(&folder).join(entry).is_file() {
                files.extend(load_crate(&workspace.root, &folder, entry)?);
            }
        }
    }
    Ok(files)
}

fn load_crate(root: &Path, folder: &str, entry: &str) -> Result<Vec<SourceFile>> {
    let mut files = Vec::new();
    let folder = root.join(folder);
    load_file(root, &folder.join(entry), Vec::new(), &folder, &mut files)?;
    Ok(files)
}

fn load_file(
    root: &Path,
    path: &Path,
    module: Vec<String>,
    children: &Path,
    files: &mut Vec<SourceFile>,
) -> Result<()> {
    let text =
        fs::read_to_string(path).with_context(|| format!("не читается {}", path.display()))?;
    let trees = lex(&text).with_context(|| format!("не разбирается {}", path.display()))?;
    if has_inner_test_gate(&trees) {
        return Ok(());
    }
    let trees = without_tests(&trees);
    let mut declared = Vec::new();
    declared_files(&trees, &module, children, &mut declared);
    files.push(SourceFile {
        path: relative(root, path),
        module,
        trees,
    });
    let own_folder = path.parent().unwrap_or(root);
    for declaration in declared {
        let (file, its_children) = match declaration.path_attribute {
            Some(explicit) => {
                let file = own_folder.join(explicit);
                let folder = children_of(&file);
                (file, folder)
            }
            None => {
                let flat = declaration
                    .folder
                    .join(format!("{}.rs", declaration.name()));
                let nested = declaration.folder.join(declaration.name()).join("mod.rs");
                let file = if flat.is_file() { flat } else { nested };
                (file, declaration.folder.join(declaration.name()))
            }
        };
        load_file(root, &file, declaration.module, &its_children, files)?;
    }
    Ok(())
}

/// Где лежат дети файла с явным путём: рядом с `mod.rs` или в папке с именем файла.
fn children_of(file: &Path) -> PathBuf {
    let folder = file.parent().unwrap_or(file);
    match file.file_stem() {
        Some(stem) if stem != "mod" => folder.join(stem),
        _ => folder.to_path_buf(),
    }
}

pub fn relative(root: &Path, path: &Path) -> String {
    let inside = path.strip_prefix(root).unwrap_or(path);
    inside
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

struct Declaration {
    module: Vec<String>,
    folder: PathBuf,
    path_attribute: Option<String>,
}

impl Declaration {
    fn name(&self) -> &str {
        self.module.last().map_or("", String::as_str)
    }
}

/// Ищет `mod имя;`, в том числе внутри встроенных модулей: у тех своя папка.
fn declared_files(trees: &[Tree], module: &[String], folder: &Path, found: &mut Vec<Declaration>) {
    for (at, tree) in trees.iter().enumerate() {
        if let Tree::Group { trees: inner, .. } = tree {
            let is_inline_module = at >= 2 && trees[at - 2].is_ident("mod");
            if !is_inline_module {
                declared_files(inner, module, folder, found);
            }
            continue;
        }
        let Some(name) = tree
            .is_ident("mod")
            .then(|| trees.get(at + 1).and_then(Tree::ident))
            .flatten()
        else {
            continue;
        };
        let mut deeper = module.to_vec();
        deeper.push(name.to_owned());
        match trees.get(at + 2) {
            Some(Tree::Group { open: '{', trees }) => {
                declared_files(trees, &deeper, &folder.join(name), found);
            }
            Some(end) if end.is_punct(";") => found.push(Declaration {
                module: deeper,
                folder: folder.to_path_buf(),
                path_attribute: path_attribute(&trees[..at]),
            }),
            _ => {}
        }
    }
}

/// `#[path = "..."]` среди атрибутов перед объявлением.
fn path_attribute(before: &[Tree]) -> Option<String> {
    before
        .iter()
        .rev()
        .take_while(|tree| !tree.is_punct(";") && tree.group('{').is_none())
        .find_map(|tree| match tree.group('[')? {
            [name, equals, Tree::Text { value }]
                if name.is_ident("path") && equals.is_punct("=") =>
            {
                Some(value.clone())
            }
            _ => None,
        })
}

fn has_inner_test_gate(trees: &[Tree]) -> bool {
    trees.windows(3).any(|window| {
        window[0].is_punct("#")
            && window[1].is_punct("!")
            && window[2].group('[').is_some_and(is_test_attribute)
    })
}

/// Атрибут, с которым элемент существует только в тестах.
fn is_test_attribute(content: &[Tree]) -> bool {
    match content {
        [name] => name.is_ident("test"),
        [name, arguments] if name.is_ident("cfg") => arguments.group('(').is_some_and(is_test_only),
        _ => false,
    }
}

/// `test`, `feature = "test-support"`, `all(.., test, ..)` и `any(..)`, где тестовые все варианты.
fn is_test_only(condition: &[Tree]) -> bool {
    match condition {
        [name] => name.is_ident("test"),
        [name, equals, Tree::Text { value }] => {
            name.is_ident("feature") && equals.is_punct("=") && value == TEST_SUPPORT
        }
        [combinator, arguments] => {
            let Some(arguments) = arguments.group('(') else {
                return false;
            };
            let mut parts = arguments
                .split(|tree| tree.is_punct(","))
                .filter(|part| !part.is_empty());
            if combinator.is_ident("all") {
                parts.any(is_test_only)
            } else if combinator.is_ident("any") {
                parts.all(is_test_only)
            } else {
                false
            }
        }
        _ => false,
    }
}

/// Вырезает всё тестовое на любой глубине.
pub fn without_tests(trees: &[Tree]) -> Vec<Tree> {
    let mut kept = Vec::new();
    let mut at = 0;
    while at < trees.len() {
        let (after_attributes, is_test) = attributes_at(trees, at);
        if is_test {
            at = item_end(trees, after_attributes);
            continue;
        }
        match &trees[at] {
            Tree::Group { open, trees } => kept.push(Tree::Group {
                open: *open,
                trees: without_tests(trees),
            }),
            other => kept.push(other.clone()),
        }
        at += 1;
    }
    kept
}

/// Где кончаются идущие подряд внешние атрибуты и есть ли среди них тестовый.
fn attributes_at(trees: &[Tree], mut at: usize) -> (usize, bool) {
    let mut is_test = false;
    while trees.get(at).is_some_and(|tree| tree.is_punct("#")) {
        let Some(content) = trees.get(at + 1).and_then(|tree| tree.group('[')) else {
            break;
        };
        is_test |= is_test_attribute(content);
        at += 2;
    }
    (at, is_test)
}

/// Конец элемента, поля, ветки `match` или оператора, начатого в `at`.
fn item_end(trees: &[Tree], at: usize) -> usize {
    let mut first = at;
    if trees.get(first).is_some_and(|tree| tree.is_ident("pub")) {
        first += 1;
        if trees
            .get(first)
            .is_some_and(|tree| tree.group('(').is_some())
        {
            first += 1;
        }
    }
    let keyword = item_keyword(trees, first);
    // Внутри `use a::{b}`, `const X: T = T { .. };` и `let x = T { .. };` фигурная скобка не конец.
    let ends_at_semicolon = matches!(keyword, "use" | "const" | "static" | "type" | "let");
    // Запятые обобщений не режут функцию и тип; запятой кончаются только поля, варианты и ветки.
    let ends_at_comma = !matches!(
        keyword,
        "fn" | "struct"
            | "enum"
            | "impl"
            | "trait"
            | "mod"
            | "union"
            | "async"
            | "unsafe"
            | "extern"
    ) && !ends_at_semicolon;
    for (position, tree) in trees.iter().enumerate().skip(at) {
        if tree.is_punct(";") || (ends_at_comma && tree.is_punct(",")) {
            return position + 1;
        }
        let is_pattern = trees
            .get(position + 1)
            .is_some_and(|next| next.is_punct("=>"));
        if !ends_at_semicolon && tree.group('{').is_some() && !is_pattern {
            return position + 1;
        }
    }
    trees.len()
}

/// Слово, по которому видно, что это за элемент. Приставки `const fn`, `unsafe impl`, `extern "C" fn`
/// пропускаются: иначе `const fn` сошла бы за константу и вырезание ушло бы в рабочий код за ней.
fn item_keyword(trees: &[Tree], mut at: usize) -> &str {
    loop {
        let word = trees.get(at).and_then(Tree::ident).unwrap_or_default();
        let next = trees.get(at + 1);
        match word {
            "const" | "async" | "unsafe"
                if next.and_then(Tree::ident).is_some_and(|next| {
                    matches!(
                        next,
                        "fn" | "const" | "async" | "unsafe" | "extern" | "impl" | "trait"
                    )
                }) =>
            {
                at += 1;
            }
            "extern" if matches!(next, Some(Tree::Text { .. })) => at += 2,
            "extern" if next.is_some_and(|next| next.is_ident("fn")) => at += 1,
            _ => return word,
        }
    }
}
