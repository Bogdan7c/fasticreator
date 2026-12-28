//! Папка программы в кеше. Всё, что в ней лежит, можно удалить: посчитается снова.
//!
//! Где она, решает программа: ни личных папок человека, ни его настроек движок не знает.
use std::{path::PathBuf, process::Command, sync::OnceLock};

/// Так окно говорит своим помощникам, где лежит кеш: настроек они не читают.
const FOR_HELPERS: &str = "FASTICREATOR_CACHE";

/// Папка для тех, кому места не назвали: проверок и программ, которые движок только пробуют.
const NOBODY_CHOSE: &str = "fasticreator-cache";

/// Папка кеша этого запуска. Меняется только с перезапуском: в ней уже работают потоки движка.
static HOME: OnceLock<PathBuf> = OnceLock::new();

/// Говорит, где держать кеш, пока до него никто не дотронулся.
pub(crate) fn choose_cache_home(chosen: PathBuf) {
    if HOME.set(chosen).is_err() {
        eprintln!("Папка кеша уже занята: новая начнёт работать после перезапуска");
    }
}

/// То же у помощника: кеш у него там, где у программы, которая его запустила. `usual` — для помощника, которого позвали
/// руками.
pub(crate) fn inherit_cache_home(usual: PathBuf) {
    choose_cache_home(from_the_program().unwrap_or(usual));
}

/// Папка кеша, с которой работает этот запуск.
pub(crate) fn cache_home() -> &'static PathBuf {
    HOME.get_or_init(|| {
        from_the_program().unwrap_or_else(|| std::env::temp_dir().join(NOBODY_CHOSE))
    })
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
