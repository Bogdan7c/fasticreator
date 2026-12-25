//! Распакованные картинки шаблонов: общая папка, где имя файла — отпечаток содержимого.
//!
//! Одинаковая картинка из двух шаблонов лежит здесь один раз. Чистка кэша сюда не заходит: на эти файлы
//! ссылаются проекты.
use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Пишет файл рядом с его местом и ставит на место, только когда он записан целиком.
pub(super) fn put_whole<E: From<io::Error>>(
    place: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), E>,
) -> Result<(), E> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let folder = place.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    // Точка в начале прячет черновик от слежения за папкой.
    let draft = folder.join(format!(".{}-{number}.part", std::process::id()));
    let written = fill(&draft, write).and_then(|()| Ok(fs::rename(&draft, place)?));
    if written.is_err()
        && let Err(error) = fs::remove_file(&draft)
        && error.kind() != io::ErrorKind::NotFound
    {
        eprintln!("Черновик {}: {error}", draft.display());
    }
    written
}

fn fill<E: From<io::Error>>(
    draft: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), E>,
) -> Result<(), E> {
    let mut file = BufWriter::new(File::create(draft)?);
    write(&mut file)?;
    file.flush()?;
    file.get_ref().sync_all()?;
    Ok(())
}

/// Место приложенного файла. `write` вызывается, только если такого содержимого ещё нет.
pub(super) fn keep<E: From<io::Error>>(
    folder: &Path,
    name: &str,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), E>,
) -> Result<PathBuf, E> {
    let place = folder.join(name);
    if !place.exists() {
        put_whole(&place, write)?;
    }
    Ok(place)
}
