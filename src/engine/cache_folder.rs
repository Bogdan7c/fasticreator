//! Папка программы в общем кеше. Всё, что в ней лежит, можно удалить: посчитается снова.
use std::path::PathBuf;

const APP_FOLDER: &str = "fasticut";

/// Папка `name` внутри кеша программы. На диске её может ещё не быть.
pub(crate) fn cache_folder(name: &str) -> PathBuf {
    let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache"));
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
        .or_else(home)
        // Домашней папки нет: временная хуже только тем, что её чистит система.
        .unwrap_or_else(std::env::temp_dir);
    base.join(APP_FOLDER).join(name)
}
