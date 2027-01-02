//! Шаг, которого не вернуть: файл заменили, убрали или записали поверх (правило 1 раздела «Five mistakes we do not repeat» в `AGENTS.md`).
//!
//! Решают его по тому, что видели раньше, а между взглядом и шагом бывает ожидание: слово редактора, замок, зависший диск. За это время на место файла встаёт чужой. Поэтому
//! умеют такой шаг немногие, и каждый назван в `lawful.txt`: сколько раз, чьи это файлы и, если человека, — какая проверка меняет мир между последним взглядом и шагом. Новое место без
//! строки красное, сколько бы раз рядом ни повторяли, что файл свой.
//!
//! Видны вызовы по имени: `fs::rename`, `File::create`, `OpenOptions::truncate`, корзина, системные переезды. Не видны запись чужими руками (FFmpeg пишет туда, куда ему сказали, в черновик)
//! и то, что делает чужой крейт; зато место, которое зовёт их, обычно само ставит готовое на место, а это видно.

use super::{lexer::Tree, ratchet::Finding, source::SourceFile};
use std::{fs, path::Path};

/// Пятое поле `lawful.txt` у файлов, которые завела сама программа: кеш, черновик, замок. Терять в них человеку нечего.
const OWN: &str = "своё";

pub const RULE: &str = "irreversible";

/// Что уничтожает или занимает место: модуль или тип и его действия.
const DEEDS: &[(&str, &[&str])] = &[
    (
        "fs",
        &[
            "copy",
            "hard_link",
            "linkat",
            "remove_dir",
            "remove_dir_all",
            "remove_file",
            "rename",
            "renameat",
            "renameat_with",
            "unlink",
            "unlinkat",
            "write",
        ],
    ),
    ("File", &["create"]),
    // Дверь к диску под работой человека: то же самое, только на виду у перебора сбоев (`disk.rs`). Где имя `disk` занято, её зовут `door`.
    ("disk", &["remove_file", "rename"]),
    ("door", &["remove_file", "rename"]),
    ("trash", &["delete", "delete_all"]),
    // То же чужими руками, и условия там не спрашивают: тот, кто зовёт, и отвечает. Условные (`replace_if`, `put_new`, `settle`) местом не считаются.
    ("atomic_file", &["replace", "replace_like"]),
    ("desktop", &["move_to_trash"]),
];
/// Считают места по файлам: который из глаголов прибавился, видно по строке.
const PLACES: &str = "места";
/// То же методом: обрезать файл, поставить временный на место.
const METHODS: &[&str] = &["set_len", "persist"];
/// Открыть и стереть прежнее: `truncate(true)`. У строк и списков `truncate` берёт число.
const WIPES: &str = "truncate";
/// Вызовы самой системы.
const SYSTEM: &[&str] = &["MoveFileExW", "ReplaceFileW", "DeleteFileW"];

/// Что не так с пятым полем строки. Файлы либо свои, либо человека, и тогда названа проверка, в которой мир меняется между последним взглядом и шагом: `путь::имя`.
pub fn wrong_proof(root: &Path, field: &str) -> Option<String> {
    if field == OWN {
        return None;
    }
    let (file, test) = field.rsplit_once("::").unwrap_or((field, ""));
    let code = fs::read_to_string(root.join(file)).unwrap_or_default();
    let is_there = code.contains(&format!("fn {test}()"));
    (!is_there).then(|| {
        format!("нет проверки `{field}`: назовите ту, где между взглядом и шагом мир меняется, или скажите `{OWN}`")
    })
}

pub fn check(code: &[SourceFile], findings: &mut Vec<Finding>) {
    for file in code {
        let mut found = Vec::new();
        scan(&file.trees, &mut found);
        findings.extend(found.into_iter().map(|(_, line)| Finding {
            rule: RULE,
            file: file.path.clone(),
            target: PLACES.to_owned(),
            line,
        }));
    }
}

fn scan(trees: &[Tree], found: &mut Vec<(String, u32)>) {
    for (at, tree) in trees.iter().enumerate() {
        let (name, line) = match tree {
            Tree::Group { trees, .. } => {
                scan(trees, found);
                continue;
            }
            Tree::Ident { name, line } => (name.as_str(), *line),
            _ => continue,
        };
        if SYSTEM.contains(&name) {
            found.push((name.to_owned(), line));
            continue;
        }
        let is_method = at > 0 && trees[at - 1].is_punct(".");
        let arguments = trees.get(at + 1).and_then(|own| own.group('('));
        let is_wipe = name == WIPES
            && arguments.is_some_and(|own| matches!(own, [word] if word.is_ident("true")));
        let is_deed = is_wipe || METHODS.contains(&name) && arguments.is_some();
        if is_method && is_deed {
            found.push((name.to_owned(), line));
            continue;
        }
        let Some((_, deeds)) = DEEDS.iter().find(|(owner, _)| *owner == name) else {
            continue;
        };
        if !trees.get(at + 1).is_some_and(|sign| sign.is_punct("::")) {
            continue;
        }
        // `fs::{rename, write}` в `use`: дальше их зовут без имени модуля, поэтому местом считают само `use`.
        let named = match trees.get(at + 2) {
            Some(Tree::Group { trees, .. }) => trees.iter().filter_map(Tree::ident).collect(),
            Some(tree) => tree.ident().into_iter().collect::<Vec<_>>(),
            None => Vec::new(),
        };
        let named = named.into_iter().filter(|name| deeds.contains(name));
        found.extend(named.map(|name| (name.to_owned(), line)));
    }
}

/// Правило ловит то, ради чего его завели.
#[cfg(test)]
mod tests {
    use super::{super::lexer::lex, scan};

    #[test]
    fn whatever_takes_or_destroys_a_place_is_seen() {
        let code = "use std::fs::{self, rename};
            fn a() { fs::remove_file(p); std::fs::write(p, b); rustix::fs::renameat_with(a, b); }
            fn b() { File::create(p); OpenOptions::new().write(true).truncate(true).open(p); file.set_len(0); }
            fn c() { trash::delete(p); unsafe { MoveFileExW(a, b, 0) }; }
            fn d() { atomic_file::replace(p, b); atomic_file::replace_if(p, b, same); }
            fn e() { disk::rename(a, b); door::remove_file(p); disk::read(p); }";
        let mut found = Vec::new();
        scan(&lex(code).unwrap(), &mut found);
        let found: Vec<_> = found.iter().map(|(name, _)| name.as_str()).collect();
        let all = [
            "rename",
            "remove_file",
            "write",
            "renameat_with",
            "create",
            "truncate",
            "set_len",
            "delete",
            "MoveFileExW",
            "replace",
            "rename",
            "remove_file",
        ];
        assert_eq!(found, all);

        let harmless = "fn a() { fs::read(p); fs::metadata(p); fs::create_dir_all(p); File::open(p); file.write(b); words.truncate(5); }";
        let mut found = Vec::new();
        scan(&lex(harmless).unwrap(), &mut found);
        assert!(found.is_empty(), "{found:?}");
    }
}
