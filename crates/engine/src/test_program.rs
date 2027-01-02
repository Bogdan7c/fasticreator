//! Программа, которую проверки запускают отдельным процессом: годится ли файл, лежащий в каталоге сборки. Пересобирают его не все
//! команды: `cargo test --bin` оставляет прежний, а `cargo build` и `cargo run` (им `xtask language` печатает язык) кладут на его место
//! программу без подставных сбоев. На такой проверка падает непонятно, поэтому сначала сверяют и то и другое.
//!
//! Список исходников cargo пишет рядом с программой, только когда о ней просили саму: `cargo build` и `cargo run`. `cargo test` строит
//! её как часть своей сборки, и на чистом каталоге списка нет. Тогда сверяют с исходниками дерева: строже, чем нужно, зато ложный отказ
//! лечится командой из него же — она и кладёт список.
use crate::solids::on_purpose;
use std::{
    fs::File,
    io::{self, BufRead as _, BufReader},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::SystemTime,
};

/// Редактор для проверок из копии `tree`. Не годится — проверка говорит, чем его пересобрать, и дальше не идёт.
#[expect(clippy::panic, reason = "это часть тестов")]
pub fn editor(program: PathBuf, tree: &Path) -> PathBuf {
    // Программа у прогона одна, а читать её целиком долго.
    static VERDICT: OnceLock<Result<(), String>> = OnceLock::new();
    if let Err(why) = VERDICT.get_or_init(|| is_fit(&program, tree)) {
        panic!("пересоберите программу: cargo build -p fasticreator --all-targets ({why})");
    }
    program
}

/// Личные места программы: чья переменная и какая папка внутри её дома. Здесь всё, что человек считает своим, и запасные папки, общие для всей машины.
const PLACES: [(&str, &str); 6] = [
    ("XDG_CONFIG_HOME", "config"),
    ("XDG_DATA_HOME", "data"),
    ("XDG_CACHE_HOME", "cache"),
    ("XDG_STATE_HOME", "state"),
    ("XDG_RUNTIME_DIR", "run"),
    ("FASTICREATOR_SPARE_FOLDERS", "spare"),
];

/// Селит программу, которую запускает проверка, в папке `home`: настроек, моделей, полок и копий человека она не видит и своего ему не оставляет. Других способов запустить её
/// отдельным процессом нет, за этим следит проверка архитектуры.
pub fn lives_in<'a>(command: &'a mut Command, home: &Path) -> &'a mut Command {
    command.env("HOME", home).env_remove("TMPDIR");
    for (variable, folder) in PLACES {
        let place = home.join(folder);
        // Не завелась — программа скажет об этом сама.
        let _ = std::fs::create_dir_all(&place);
        command.env(variable, place);
    }
    command
}

/// Настоящие запасные папки этой машины: в них проверкам делать нечего.
pub fn real_spare_folders() -> [PathBuf; 2] {
    [PathBuf::from("/var/tmp"), PathBuf::from("/tmp")]
}

/// Собрана ли `program` из того, что сейчас лежит в дереве рядом с `own_source`. Сверяют то же, по чему решает сам cargo: рядом с
/// программой он пишет список её исходников, и ни один из них не должен быть новее неё. Отказ называет, что не так.
pub fn is_fresh(program: &Path, own_source: &Path) -> Result<(), String> {
    let built = modified(program).ok_or("она не собрана")?;
    let listed = std::fs::read_to_string(program.with_extension("d"))
        .map_err(|error| format!("рядом нет списка её исходников: {error}"))?;
    let sources = sources(&listed);
    // Общий каталог сборки: последней там могла собрать соседняя копия, и все её файлы старые.
    if !sources.iter().any(|source| source == own_source) {
        return Err("она собрана из другой копии".to_owned());
    }
    for source in sources {
        let changed =
            modified(&source).ok_or_else(|| format!("исходника {} уже нет", source.display()))?;
        if changed > built {
            return Err(format!("{} изменён после сборки", source.display()));
        }
    }
    Ok(())
}

/// Откуда собирают программу, когда списка исходников нет: всё, что в этих папках, и все они для неё свои.
const OWN_FOLDERS: [&str; 3] = ["src", "crates", "docs/core"];

/// Не менялось ли в дереве что-нибудь после сборки `program`. Ответ на случай без списка: какие файлы из дерева вошли в программу,
/// неизвестно, поэтому сверяют все.
fn is_newer_than_tree(program: &Path, tree: &Path) -> Result<(), String> {
    let built = modified(program).ok_or("она не собрана")?;
    let mut folders: Vec<PathBuf> = OWN_FOLDERS.iter().map(|name| tree.join(name)).collect();
    while let Some(folder) = folders.pop() {
        let unread = |error| format!("не читается {}: {error}", folder.display());
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            // Такой папки в дереве может и не быть.
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(unread(error)),
        };
        for entry in entries {
            let entry = entry.map_err(unread)?;
            if entry.file_type().map_err(unread)?.is_dir() {
                folders.push(entry.path());
            } else if modified(&entry.path()).is_some_and(|changed| changed > built) {
                return Err(format!("{} изменён после сборки", entry.path().display()));
            }
        }
    }
    Ok(())
}

/// Свежая и с подставными сбоями.
fn is_fit(program: &Path, tree: &Path) -> Result<(), String> {
    if program.with_extension("d").exists() {
        is_fresh(program, &tree.join("src/main.rs"))?;
    } else {
        is_newer_than_tree(program, tree)?;
    }
    let has_faults =
        holds(program, on_purpose::MARK).map_err(|error| format!("она не читается: {error}"))?;
    has_faults
        .then_some(())
        .ok_or_else(|| "в ней нет подставных сбоев: её собрали не для проверок".to_owned())
}

/// Есть ли `mark` в файле. Программа велика, поэтому целиком её в памяти не держат, а режут по первому знаку метки.
fn holds(file: &Path, mark: &str) -> io::Result<bool> {
    let mark = mark.as_bytes();
    let pieces = BufReader::new(File::open(file)?).split(mark[0]);
    for piece in pieces.skip(1) {
        if piece?.starts_with(&mark[1..]) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn modified(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|own| own.modified()).ok()
}

/// Пути из списка вида `программа: исходник исходник…`. Пробел внутри пути cargo пишет с обратной чертой.
fn sources(listed: &str) -> Vec<PathBuf> {
    let Some((_, listed)) = listed.split_once(": ") else {
        return Vec::new();
    };
    let listed = listed.trim_end().replace("\\ ", "\0");
    let paths = listed.split(' ').filter(|path| !path.is_empty());
    paths
        .map(|path| PathBuf::from(path.replace('\0', " ")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use document::test_support::TempDir;
    use std::time::Duration;

    /// Копия с двумя исходниками (у одного пробел в имени) и программа, собранная из неё после них, с подставными сбоями.
    fn built() -> (TempDir, PathBuf) {
        let tree = TempDir::new("program-built");
        std::fs::create_dir(tree.file("src")).unwrap();
        let sources = [tree.file("src/main.rs"), tree.file("src/two words.rs")];
        let program = tree.file("fasticreator");
        for source in &sources {
            write(source, "", 20);
        }
        // Перед меткой стоит её же первый знак: он в программе не один.
        write(&program, &format!("код~{}код", on_purpose::MARK), 10);
        let listed: Vec<String> = sources
            .iter()
            .map(|path| path.to_str().unwrap().replace(' ', "\\ "))
            .collect();
        let listed = format!("{}: {}\n", program.display(), listed.join(" "));
        std::fs::write(tree.file("fasticreator.d"), listed).unwrap();
        (tree, program)
    }

    /// Файл, записанный столько секунд назад.
    fn write(path: &Path, content: &str, seconds: u64) {
        std::fs::write(path, content).unwrap();
        age(path, seconds);
    }

    fn age(path: &Path, seconds: u64) {
        let file = File::options().write(true).open(path).unwrap();
        let then = SystemTime::now() - Duration::from_secs(seconds);
        file.set_modified(then).unwrap();
    }

    fn refusal(tree: &TempDir, program: &Path) -> String {
        is_fit(program, tree.path()).unwrap_err()
    }

    #[test]
    fn a_fresh_program_with_faults_is_taken() {
        let (tree, program) = built();
        assert_eq!(is_fit(&program, tree.path()), Ok(()));
    }

    /// Та же свежая программа, какой её кладут `cargo build` и `cargo run`.
    #[test]
    fn a_program_without_faults_is_refused() {
        let (tree, program) = built();
        write(&program, "код~код", 10);
        assert!(refusal(&tree, &program).starts_with("в ней нет подставных сбоев"));
    }

    #[test]
    fn a_source_changed_after_the_build_is_named() {
        let (tree, program) = built();
        age(&tree.file("src/two words.rs"), 0);
        assert!(refusal(&tree, &program).ends_with("two words.rs изменён после сборки"));
    }

    #[test]
    fn a_removed_source_is_named() {
        let (tree, program) = built();
        std::fs::remove_file(tree.file("src/two words.rs")).unwrap();
        assert!(refusal(&tree, &program).ends_with("two words.rs уже нет"));
    }

    #[test]
    fn a_program_of_another_copy_is_refused() {
        let (_tree, program) = built();
        let other = TempDir::new("program-other");
        assert_eq!(refusal(&other, &program), "она собрана из другой копии");
    }

    #[test]
    fn a_missing_program_is_refused() {
        let (tree, program) = built();
        std::fs::remove_file(&program).unwrap();
        assert_eq!(refusal(&tree, &program), "она не собрана");
        std::fs::remove_file(tree.file("fasticreator.d")).unwrap();
        assert_eq!(refusal(&tree, &program), "она не собрана");
    }

    /// Так лежит программа после `cargo test` на чистом каталоге: списка рядом нет.
    #[test]
    fn a_program_without_a_list_is_taken_while_the_tree_is_older() {
        let (tree, program) = built();
        std::fs::remove_file(tree.file("fasticreator.d")).unwrap();
        assert_eq!(is_fit(&program, tree.path()), Ok(()));
        age(&tree.file("src/two words.rs"), 0);
        assert!(refusal(&tree, &program).ends_with("two words.rs изменён после сборки"));
    }

    /// Список требуют там, где без него не понять, что собрано именно это: например, у примера.
    #[test]
    fn a_missing_list_is_refused_where_it_is_asked_for() {
        let (tree, program) = built();
        std::fs::remove_file(tree.file("fasticreator.d")).unwrap();
        let refused = is_fresh(&program, &tree.file("src/main.rs")).unwrap_err();
        assert!(refused.starts_with("рядом нет списка"));
    }
}
