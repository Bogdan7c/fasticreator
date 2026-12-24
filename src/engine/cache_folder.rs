//! Папка программы в кеше. Всё, что в ней лежит, можно удалить: посчитается снова.
use std::{path::PathBuf, process::Command, sync::OnceLock};

const APP_FOLDER: &str = "fasticut";
/// Так окно говорит своим помощникам, где лежит кеш: настроек они не читают.
const FOR_HELPERS: &str = "FASTICUT_CACHE";

/// Папка кеша этого запуска. Меняется только с перезапуском: в ней уже работают потоки движка.
static HOME: OnceLock<PathBuf> = OnceLock::new();

/// Говорит, где держать кеш, пока до него никто не дотронулся. `None` — в обычном месте.
pub(crate) fn choose_cache_home(chosen: Option<PathBuf>) {
    let home = chosen.unwrap_or_else(usual_cache_home);
    if HOME.set(home).is_err() {
        eprintln!("Папка кеша уже занята: новая начнёт работать после перезапуска");
    }
}

/// Папка кеша, с которой работает этот запуск.
pub(crate) fn cache_home() -> &'static PathBuf {
    HOME.get_or_init(|| {
        let from_window = std::env::var_os(FOR_HELPERS).filter(|folder| !folder.is_empty());
        from_window.map_or_else(usual_cache_home, PathBuf::from)
    })
}

/// Помощник работает с тем же кешем, что и окно.
pub(crate) fn share_cache_home(helper: &mut Command) -> &mut Command {
    helper.env(FOR_HELPERS, cache_home())
}

/// Место кеша, пока владелец не выбрал другое.
pub(crate) fn usual_cache_home() -> PathBuf {
    let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache"));
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
        .or_else(home)
        // Домашней папки нет: временная хуже только тем, что её чистит система.
        .unwrap_or_else(std::env::temp_dir);
    base.join(APP_FOLDER)
}

/// Папка `name` внутри кеша программы. На диске её может ещё не быть.
pub(crate) fn cache_folder(name: &str) -> PathBuf {
    cache_home().join(name)
}
