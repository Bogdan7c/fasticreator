//! Чем службе не писать на диск: модули, которые пишут сами, и то, что они отдают наружу.
//!
//! Запрета на `fs` мало: записать можно и чужими руками, `document::atomic_file::replace`. Файл встал бы на место мимо образца — без разрешения ядра, без согласия на замену и
//! без пометки на случай падения, а проверка молчала бы.
//!
//! Списка таких модулей руками не ведут: пишет ли модуль, видно по нему самому. Служба не называет его ни в пути, ни под другим именем. Исключение — образец служб: в нём
//! черновикам и место. Движок сюда не входит: пишет он туда, куда ему сказали, то есть в черновик, и на свои полки.

use super::{lexer::Tree, source::SourceFile};
use std::collections::BTreeSet;

/// Чем пишут: `fs::write`, `File::create`.
const WRITES: &[(&str, &[&str])] = &[
    (
        "fs",
        &[
            "write",
            "rename",
            "copy",
            "hard_link",
            "remove_file",
            "remove_dir",
            "remove_dir_all",
            "create_dir",
            "create_dir_all",
            "set_permissions",
        ],
    ),
    ("File", &["create", "create_new", "options"]),
    ("OpenOptions", &["new"]),
];
/// Образец служб: свои черновики он пишет сам.
const PATTERN: &str = "src/session/works/";
/// То же самое, но под именем соседнего модуля или другого крейта.
const OTHERWISE: &[&str] = &[
    "AtomicProjectWriter",
    "free_place",
    "save_document",
    "save_over",
];

/// Имена модулей программы и документа, которые пишут на диск.
pub fn modules<'a>(code: impl IntoIterator<Item = &'a SourceFile>) -> BTreeSet<String> {
    let writing = code
        .into_iter()
        .filter(|file| !file.path.starts_with(PATTERN) && writes(&file.trees));
    writing
        .filter_map(|file| file.module.last().cloned())
        .collect()
}

fn writes(trees: &[Tree]) -> bool {
    trees.iter().enumerate().any(|(at, tree)| {
        if let Tree::Group { trees, .. } = tree {
            return writes(trees);
        }
        let mut known = WRITES.iter();
        let known = known.find(|(owner, _)| tree.is_ident(owner));
        let called = trees.get(at + 1).filter(|sign| sign.is_punct("::"));
        let called = called.and_then(|_| trees.get(at + 2)?.ident());
        known.is_some_and(|(_, deeds)| called.is_some_and(|name| deeds.contains(&name)))
    })
}

/// Где в этом файле пишут чужими руками.
pub fn scan(trees: &[Tree], modules: &BTreeSet<String>, found: &mut Vec<(String, u32)>) {
    for (at, tree) in trees.iter().enumerate() {
        let (name, line) = match tree {
            Tree::Group { trees, .. } => {
                scan(trees, modules, found);
                continue;
            }
            Tree::Ident { name, line } => (name, *line),
            _ => continue,
        };
        // Слово само по себе бывает и переменной, поэтому модуль узнают по соседям: он стоит в пути или его зовут иначе.
        let before = at.checked_sub(1).map(|before| &trees[before]);
        let is_in_path = before.is_some_and(|sign| sign.is_punct("::"))
            || trees
                .get(at + 1)
                .is_some_and(|next| next.is_punct("::") || next.is_ident("as"));
        let is_writer = is_in_path && modules.contains(name);
        if is_writer || OTHERWISE.contains(&name.as_str()) {
            found.push((name.clone(), line));
        }
    }
}
