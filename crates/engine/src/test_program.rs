//! Программа, которую проверки запускают отдельным процессом: годится ли файл, лежащий в каталоге сборки. Пересобирают его не все
//! команды: `cargo test --bin` оставляет прежний, а `cargo build` и `cargo run` (им `xtask language` печатает язык) кладут на его место
//! программу без подставных сбоев. На такой проверка падает непонятно, поэтому сначала сверяют и то и другое.
use crate::solids::on_purpose;
use std::{
    fs::File,
    io::{self, BufRead as _, BufReader},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::SystemTime,
};

/// Редактор для проверок из копии `tree`. Не годится — проверка говорит, чем его пересобрать, и дальше не идёт.
#[expect(clippy::panic, reason = "это часть тестов")]
pub fn editor(program: PathBuf, tree: &Path) -> PathBuf {
    // Программа у прогона одна, а читать её целиком долго.
    static VERDICT: OnceLock<Result<(), String>> = OnceLock::new();
    if let Err(why) = VERDICT.get_or_init(|| is_fit(&program, tree)) {
        panic!("пересоберите программу: cargo test -p fasticreator --no-run ({why})");
    }
    program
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

/// Свежая и с подставными сбоями.
fn is_fit(program: &Path, tree: &Path) -> Result<(), String> {
    is_fresh(program, &tree.join("src/main.rs"))?;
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
    fn a_missing_program_or_list_is_refused() {
        let (tree, program) = built();
        std::fs::remove_file(tree.file("fasticreator.d")).unwrap();
        assert!(refusal(&tree, &program).starts_with("рядом нет списка"));
        std::fs::remove_file(&program).unwrap();
        assert_eq!(refusal(&tree, &program), "она не собрана");
    }
}
