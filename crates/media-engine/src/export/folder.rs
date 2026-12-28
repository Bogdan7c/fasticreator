//! Папка, которую держат открытой: всё, что в ней делают, делают в ней самой, куда бы ни повело её имя.
use super::place::{Identity, IfTaken, Links};
use rustix::{
    fd::{AsFd, AsRawFd, OwnedFd},
    fs::{self, AtFlags, Mode, OFlags, RenameFlags},
    io::Errno,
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

    pub fn has(&self, name: &OsStr) -> bool {
        self.stat(name).is_ok()
    }

    /// Лежит ли под этим именем именно этот файл.
    pub fn holds(&self, name: &OsStr, file: Identity) -> bool {
        self.stat(name).is_ok_and(|known| known == file)
    }

    fn stat(&self, name: &OsStr) -> io::Result<Identity> {
        let known = fs::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
        Ok(identity_of(&known))
    }

    pub fn remove(&self, name: &OsStr) -> io::Result<()> {
        Ok(fs::unlinkat(&self.0, name, AtFlags::empty())?)
    }

    /// Даёт файлу другое имя одним движением. После жёсткой ссылки прежнее имя остаётся: его убирает зовущий.
    pub fn move_within(&self, from: &OsStr, to: &OsStr, if_taken: IfTaken) -> io::Result<()> {
        let folder = &self.0;
        match if_taken {
            IfTaken::Replace => fs::renameat(folder, from, folder, to)?,
            IfTaken::Refuse => {
                match fs::renameat_with(folder, from, folder, to, RenameFlags::NOREPLACE) {
                    // Файловая система так не умеет. Жёсткая ссылка занятое место тоже не трогает.
                    Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => self.link(from, to)?,
                    moved => moved?,
                }
            }
        }
        Ok(())
    }

    fn link(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        Ok(fs::linkat(&self.0, from, &self.0, to, AtFlags::empty())?)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Где переезд без замены не поддержан, место занимает жёсткая ссылка: занятое она тоже не трогает.
    #[test]
    fn a_link_takes_the_place_only_when_it_is_free() {
        let path = std::env::temp_dir().join(format!("fasticreator-link-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let folder = Folder::open(&path, Links::Refuse).unwrap();
        let (from, to) = (OsStr::new("draft"), OsStr::new("film.mp4"));
        std::fs::write(path.join(from), "новое").unwrap();
        folder.link(from, to).unwrap();
        assert_eq!(std::fs::read_to_string(path.join(to)).unwrap(), "новое");
        let taken = folder.link(from, to).unwrap_err();
        assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
        std::fs::remove_dir_all(path).unwrap();
    }
}
