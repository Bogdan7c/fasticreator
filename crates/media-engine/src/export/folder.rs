//! Папка, которую держат открытой: всё, что в ней делают, делают в ней самой, куда бы ни повело её имя.
use super::place::{FileMark, Identity, Landing, Links};
use free_place::Settled;
use rustix::{
    fd::{AsFd, AsRawFd, OwnedFd},
    fs::{self, AtFlags, Mode, OFlags},
};
use std::{
    ffi::OsStr,
    fs::File,
    io,
    path::{Path, PathBuf},
};

/// Права нового файла до поправки системы (`umask`): как у всякого обычного файла.
const USUAL_RIGHTS: u32 = 0o666;

pub(super) struct Folder(OwnedFd);

impl Folder {
    pub fn open(path: &Path, links: Links) -> io::Result<Self> {
        let mut flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
        if links == Links::Refuse {
            flags |= OFlags::NOFOLLOW;
        }
        Ok(Self(fs::open(path, flags, Mode::empty())?))
    }

    pub fn identity(&self) -> io::Result<Identity> {
        Ok(identity_of(&fs::fstat(&self.0)?))
    }

    /// Где она лежит сейчас, без единой ссылки. Путь берут у открытой папки, а не у имени: подменить его нечем.
    pub fn real_path(&self) -> io::Result<PathBuf> {
        std::fs::read_link(by_descriptor(&self.0))
    }

    /// Заводит новый файл. Занятое имя — отказ, что бы под ним ни лежало: файл, ссылка или ссылка в никуда.
    pub fn create_new(&self, name: &OsStr) -> io::Result<File> {
        let flags =
            OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mode = Mode::from_raw_mode(USUAL_RIGHTS);
        Ok(fs::openat(&self.0, name, flags, mode)?.into())
    }

    pub fn identity_of_opened(file: &File) -> io::Result<Identity> {
        Ok(identity_of(&fs::fstat(file)?))
    }

    /// Путь к уже открытому файлу. Ведёт в него самого, а не к имени: подменить файл под записью нельзя.
    pub fn way_into(&self, _: &OsStr, file: &File) -> PathBuf {
        by_descriptor(file)
    }

    /// Что лежит под этим именем. Ссылка — сама по себе.
    pub fn mark(&self, name: &OsStr) -> Option<FileMark> {
        let known = self.stat(name).ok()?;
        Some(FileMark {
            file: identity_of(&known),
            bytes: known.st_size as u64,
            modified: (known.st_mtime, known.st_mtime_nsec as i64),
            changed: (known.st_ctime, known.st_ctime_nsec as i64),
        })
    }

    /// Лежит ли под этим именем именно этот файл.
    pub fn holds(&self, name: &OsStr, file: Identity) -> bool {
        self.stat(name)
            .is_ok_and(|known| identity_of(&known) == file)
    }

    fn stat(&self, name: &OsStr) -> io::Result<fs::Stat> {
        Ok(fs::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?)
    }

    pub fn remove(&self, name: &OsStr) -> io::Result<()> {
        Ok(fs::unlinkat(&self.0, name, AtFlags::empty())?)
    }

    /// Даёт файлу другое имя одним движением.
    pub fn move_within(&self, from: &OsStr, to: &OsStr, landing: Landing) -> io::Result<Settled> {
        match landing {
            Landing::Over => fs::renameat(&self.0, from, &self.0, to)?,
            Landing::Free => return free_place::settle_within(&self.0, from, to),
        }
        Ok(Settled::default())
    }
}

fn identity_of(known: &fs::Stat) -> Identity {
    Identity {
        device: known.st_dev,
        number: known.st_ino,
    }
}

/// Ссылка ядра на открытое: ведёт в него, как бы его ни переименовали.
fn by_descriptor(opened: &impl AsFd) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", opened.as_fd().as_raw_fd()))
}
