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

/// Дописанный файл, которому ещё не дали места. Не понадобился — исчезает сам.
pub(super) struct Draft(PathBuf);

impl Draft {
    /// Пишет его в ту же папку, где ему лежать: переезд обязан быть одним движением.
    pub(super) fn write<E: From<io::Error>>(
        folder: &Path,
        write: impl FnOnce(&mut BufWriter<File>) -> Result<(), E>,
    ) -> Result<Self, E> {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(folder)?;
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        // Точка в начале прячет черновик от слежения за папкой.
        let draft = Self(folder.join(format!(".{}-{number}.part", std::process::id())));
        let mut file = BufWriter::new(File::create(draft.path())?);
        write(&mut file)?;
        file.flush()?;
        file.get_ref().sync_all()?;
        Ok(draft)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }

    /// Ставит готовое на место, если там всё ещё то, что думали; иначе [`AlreadyExists`](io::ErrorKind::AlreadyExists), и чужое цело.
    /// Свободно ли оно, решает сам переезд, а прежний файл сверяют вплотную к переименованию, как у файла проекта.
    pub(super) fn settle(&self, over: Over, place: &Path) -> io::Result<()> {
        match over {
            // Остался черновик рядом с готовым — уберёт его `Drop`.
            Over::Nothing => settle(&self.0, place).map(drop),
            Over::Same(seen) if FileStamp::at(place) != Some(seen) => {
                Err(io::ErrorKind::AlreadyExists.into())
            }
            Over::Same(_) | Over::ItsOwnCopy => fs::rename(&self.0, place),
        }
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        // После переезда под прежним именем пусто.
        if let Err(error) = fs::remove_file(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            eprintln!("Черновик {}: {error}", self.0.display());
        }
    }
}

/// Пишет файл рядом с его местом и ставит на место, только когда он записан целиком.
pub(super) fn put_whole<E: From<io::Error>>(
    place: &Path,
    over: Over,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), E>,
) -> Result<(), E> {
    let folder = place.parent().unwrap_or(Path::new("."));
    Ok(Draft::write(folder, write)?.settle(over, place)?)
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
