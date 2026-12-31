//! То же, что `folder`, для систем, где папку не держат открытой так, чтобы работать в ней без имени.
//!
//! Обещание здесь слабее, и это честно: имя временного файла так же не угадать, заводят его так же исключительно, чужого под ним
//! не удаляют, а занятого места не трогают. Но FFmpeg пишет по имени, и папку, подменённую посреди записи, узнают только
//! перед публикацией.
use super::place::{FileMark, Identity, Landing, Links};
use free_place::Settled;
use std::{
    ffi::OsStr,
    fs::{self, File, Metadata, OpenOptions},
    io,
    path::{Path, PathBuf},
};

pub(super) struct Folder(PathBuf);

impl Folder {
    pub fn open(path: &Path, links: Links) -> io::Result<Self> {
        let known = match links {
            Links::Refuse => fs::symlink_metadata(path)?,
            Links::Follow => fs::metadata(path)?,
        };
        if !known.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        Ok(Self(path.to_owned()))
    }

    pub fn identity(&self) -> io::Result<Identity> {
        identity_of(&fs::metadata(&self.0)?)
    }

    pub fn real_path(&self) -> io::Result<PathBuf> {
        self.0.canonicalize()
    }

    /// Занятое имя — отказ, что бы под ним ни лежало: по ссылке исключительное создание не идёт.
    pub fn create_new(&self, name: &OsStr) -> io::Result<File> {
        let mut options = OpenOptions::new();
        let options = options.read(true).write(true).create_new(true);
        options.open(self.0.join(name))
    }

    pub fn identity_of_opened(file: &File) -> io::Result<Identity> {
        identity_of(&file.metadata()?)
    }

    pub fn way_into(&self, name: &OsStr, _: &File) -> PathBuf {
        self.0.join(name)
    }

    /// Что лежит под этим именем. Ссылка — сама по себе.
    pub fn mark(&self, name: &OsStr) -> Option<FileMark> {
        let known = fs::symlink_metadata(self.0.join(name)).ok()?;
        let modified = known.modified().ok()?;
        let modified = modified.duration_since(std::time::UNIX_EPOCH);
        let modified = modified.map_or((0, 0), |since| {
            (since.as_secs() as i64, i64::from(since.subsec_nanos()))
        });
        Some(FileMark {
            file: identity_of(&known).ok()?,
            bytes: known.len(),
            modified,
            // Второго времени здесь не узнать.
            changed: modified,
        })
    }

    pub fn holds(&self, name: &OsStr, file: Identity) -> bool {
        let known = fs::symlink_metadata(self.0.join(name));
        known.is_ok_and(|known| identity_of(&known).is_ok_and(|known| known == file))
    }

    pub fn remove(&self, name: &OsStr) -> io::Result<()> {
        fs::remove_file(self.0.join(name))
    }

    pub fn move_within(&self, from: &OsStr, to: &OsStr, landing: Landing) -> io::Result<Settled> {
        let (from, to) = (self.0.join(from), self.0.join(to));
        match landing {
            Landing::Over => fs::rename(from, to)?,
            Landing::Free => return free_place::settle(&from, &to),
        }
        Ok(Settled::default())
    }
}

#[cfg(unix)]
fn identity_of(known: &Metadata) -> io::Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    Ok(Identity {
        device: known.dev(),
        number: known.ino(),
    })
}

/// Номера файла здесь безопасным вызовом не узнать. Имя у временного файла своё, случайное, и мига его создания хватает, чтобы
/// не принять за него чужой.
#[cfg(not(unix))]
fn identity_of(known: &Metadata) -> io::Result<Identity> {
    let created = known.created()?;
    let since = created.duration_since(std::time::UNIX_EPOCH);
    Ok(Identity {
        device: 0,
        number: since.map_or(0, |since| since.as_nanos() as u64),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_place_and_a_taken_name_are_left_alone() {
        let path = std::env::temp_dir().join(format!("fasticreator-named-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        let folder = Folder::open(&path, Links::Refuse).unwrap();
        assert_eq!(folder.real_path().unwrap(), path.canonicalize().unwrap());
        let (draft, film) = (OsStr::new("draft"), OsStr::new("film.mp4"));
        let file = folder.create_new(draft).unwrap();
        let own = Folder::identity_of_opened(&file).unwrap();
        assert!(folder.holds(draft, own) && folder.create_new(draft).is_err());
        fs::write(folder.way_into(draft, &file), "новое").unwrap();
        fs::write(path.join(film), "чужое").unwrap();
        let refused = folder.move_within(draft, film, Landing::Free);
        assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(path.join(film)).unwrap(), "чужое");
        let settled = folder.move_within(draft, film, Landing::Over);
        assert!(settled.unwrap().draft_stays.is_none());
        assert_eq!(fs::read_to_string(path.join(film)).unwrap(), "новое");
        assert!(folder.mark(draft).is_none() && folder.holds(film, own));
        folder.remove(film).unwrap();
        assert!(
            folder.identity().is_ok() && Folder::open(&path.join("no"), Links::Follow).is_err()
        );
        fs::remove_dir_all(path).unwrap();
    }
}
