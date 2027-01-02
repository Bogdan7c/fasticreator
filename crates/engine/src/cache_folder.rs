//! Папка программы в кеше. Всё, что в ней лежит, можно удалить: посчитается снова.
//!
//! Где она, решает программа: ни личных папок человека, ни его настроек движок не знает.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

/// Так окно говорит своим помощникам, где лежит кеш: настроек они не читают.
const FOR_HELPERS: &str = "FASTICREATOR_CACHE";

/// Папка для тех, кому места не назвали: проверок и программ, которые движок только пробуют.
const NOBODY_CHOSE: &str = "fasticreator-cache";

/// Папка кеша этого запуска. Меняется только с перезапуском: в ней уже работают потоки движка.
static HOME: OnceLock<PathBuf> = OnceLock::new();

/// Говорит, где держать кеш, пока до него никто не дотронулся.
pub fn choose_cache_home(chosen: PathBuf) {
    if HOME.set(chosen).is_err() {
        eprintln!("Папка кеша уже занята: новая начнёт работать после перезапуска");
    }
}

/// То же у помощника: кеш у него там, где у программы, которая его запустила. `usual` — для помощника, которого позвали
/// руками.
pub fn inherit_cache_home(usual: PathBuf) {
    choose_cache_home(from_the_program().unwrap_or(usual));
}

/// Папка кеша, с которой работает этот запуск.
pub fn cache_home() -> &'static PathBuf {
    HOME.get_or_init(|| {
        from_the_program().unwrap_or_else(|| nobody_chose(std::env::current_exe().ok().as_deref()))
    })
}

/// У каждой сборки своя папка: проверки двух копий репозитория, которые идут рядом, не читают ответы друг друга.
/// Имя зависит от места сборки, а не от запуска, иначе временная папка росла бы с каждым прогоном.
fn nobody_chose(program: Option<&Path>) -> PathBuf {
    let mut place = DefaultHasher::new();
    program.and_then(Path::parent).hash(&mut place);
    std::env::temp_dir().join(format!("{NOBODY_CHOSE}-{:016x}", place.finish()))
}

fn from_the_program() -> Option<PathBuf> {
    let folder = std::env::var_os(FOR_HELPERS).filter(|folder| !folder.is_empty());
    folder.map(PathBuf::from)
}

/// Помощник работает с тем же кешем, что и тот, кто его зовёт.
pub(crate) fn share_cache_home(helper: &mut Command) -> &mut Command {
    helper.env(FOR_HELPERS, cache_home())
}

/// Папка `name` внутри кеша программы. На диске её может ещё не быть.
pub(crate) fn cache_folder(name: &str) -> PathBuf {
    cache_home().join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_builds_do_not_share_the_nameless_folder() {
        let folder = |program: &str| nobody_chose(Some(Path::new(program)));
        assert_ne!(folder("/one/debug/deps/a"), folder("/two/debug/deps/a"));
        assert_eq!(folder("/one/debug/deps/a"), folder("/one/debug/deps/b"));
        // Место сборки узнать не вышло: папка всё равно есть и лежит во временной.
        assert!(nobody_chose(None).starts_with(std::env::temp_dir()));
    }

    #[test]
    fn this_run_works_in_a_folder_of_its_own_build() {
        let own = nobody_chose(std::env::current_exe().ok().as_deref());
        if from_the_program().is_none() {
            assert_eq!(cache_home(), &own);
        }
    }
}
