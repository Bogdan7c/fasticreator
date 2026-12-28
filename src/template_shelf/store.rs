//! Распакованные картинки шаблонов: общая папка, где имя файла — отпечаток содержимого.
//!
//! Одинаковая картинка из двух шаблонов лежит здесь один раз. Чистка кэша сюда не заходит: на эти файлы
//! ссылаются проекты.
use crate::atomic_file::settle;
use document::file_stamp::FileStamp;
use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Что может лежать на месте файла в миг, когда его ставят.
#[derive(Debug, Clone, Copy)]
pub(super) enum Over {
    /// Ничего: место выбрали свободным.
    Nothing,
    /// Файл, каким его видели.
    Same(FileStamp),
    /// Имя сделано из содержимого, и другому там не бывать.
    ItsOwnCopy,
}

impl Over {
    /// Ставит готовое на место, если там всё ещё то, что думали. Свободно ли оно, решает сам переезд, а прежний файл сверяют вплотную к
    /// переименованию, как у файла проекта.
    fn settle(self, draft: &Path, place: &Path) -> io::Result<()> {
        match self {
            Self::Nothing => settle(draft, place),
            Self::Same(seen) if FileStamp::at(place) != Some(seen) => {
                Err(io::ErrorKind::AlreadyExists.into())
            }
            Self::Same(_) | Self::ItsOwnCopy => fs::rename(draft, place),
        }
    }
}

/// Пишет файл рядом с его местом и ставит на место, только когда он записан целиком. Место заняли чужим —
/// [`AlreadyExists`](io::ErrorKind::AlreadyExists), и чужое цело.
pub(super) fn put_whole<E: From<io::Error>>(
    place: &Path,
    over: Over,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), E>,
) -> Result<(), E> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let folder = place.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    // Точка в начале прячет черновик от слежения за папкой.
    let draft = folder.join(format!(".{}-{number}.part", std::process::id()));
    let written = fill(&draft, write).and_then(|()| Ok(over.settle(&draft, place)?));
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
        put_whole(&place, Over::ItsOwnCopy, write)?;
    }
    Ok(place)
}
