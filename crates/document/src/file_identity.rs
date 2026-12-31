//! Который это файл, что бы в него ни писали и сколько бы ни прошло времени.
//!
//! Имя для этого не годится: по нему к чужому дню может лежать уже другой файл. Приметы ([`FileStamp`](crate::file_stamp::FileStamp)) тоже: они меняются с каждой записью.
//! А спрашивает об этом тот, кто собирается свой файл убрать, и ошибка здесь стоит человеку его работы.
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::Path,
};

/// Ссылка на файл — это сама ссылка, а не то, куда она ведёт.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileIdentity {
    device: u64,
    number: u64,
    /// Когда файл появился, в счёте самой системы. Номер ушедшего файла диск вправе отдать следующему, а этого мига тот не повторит. `None` — диск его не знает.
    born: Option<u64>,
}

impl FileIdentity {
    /// `None` — система о файле не говорит.
    pub fn of(file: &File) -> Option<Self> {
        #[cfg(unix)]
        return file.metadata().ok().as_ref().map(Self::read);
        #[cfg(windows)]
        return Self::read(file);
    }

    /// Файл, который лежит там сейчас. `None` — его нет, или система о нём не говорит.
    pub fn at(path: &Path) -> Option<Self> {
        let found = fs::symlink_metadata(path).ok()?;
        #[cfg(unix)]
        return Some(Self::read(&found));
        // По имени номера здесь не узнать, а открыть ссылку значило бы открыть чужое.
        #[cfg(windows)]
        return Self::read(&File::open(path).ok().filter(|_| found.is_file())?);
    }

    /// Он ли это наверняка, хотя между двумя взглядами его никто не держал открытым.
    pub fn is_surely(&self, other: &Self) -> bool {
        self == other && self.born.is_some()
    }

    #[cfg(unix)]
    fn read(file: &fs::Metadata) -> Self {
        use std::{os::unix::fs::MetadataExt as _, time::UNIX_EPOCH};
        let born = file.created().ok();
        let born = born.and_then(|born| born.duration_since(UNIX_EPOCH).ok());
        Self {
            device: file.dev(),
            number: file.ino(),
            born: born.and_then(|born| u64::try_from(born.as_nanos()).ok()),
        }
    }

    #[cfg(windows)]
    fn read(file: &File) -> Option<Self> {
        let found = winapi_util::file::information(file).ok()?;
        Some(Self {
            device: found.volume_serial_number(),
            number: found.file_index(),
            born: found.creation_time(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    /// Дописали — тот же файл, переименовали — тоже. А другой под тем же именем — уже не он, хотя бы внутри лежало то же самое.
    #[test]
    fn a_file_is_known_by_itself_and_not_by_its_name() {
        let folder = TempDir::new("identity");
        let (path, moved) = (folder.file("draft"), folder.file("moved"));
        let file = File::create_new(&path).unwrap();
        let own = FileIdentity::of(&file).unwrap();
        assert_eq!(FileIdentity::at(&path), Some(own));
        fs::write(&path, "written").unwrap();
        assert_eq!(FileIdentity::at(&path), Some(own));
        fs::rename(&path, &moved).unwrap();
        assert_eq!(FileIdentity::at(&path), None);
        assert_eq!(FileIdentity::at(&moved), Some(own));
        fs::write(&path, "written").unwrap();
        assert_ne!(FileIdentity::at(&path), Some(own));
    }

    /// Ссылка на свой файл — не он: уберут её, и человек останется без ссылки.
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_file_is_not_that_file() {
        let folder = TempDir::new("identity-link");
        let (path, link) = (folder.file("draft"), folder.file("link"));
        let file = File::create_new(&path).unwrap();
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert_ne!(FileIdentity::at(&link), FileIdentity::of(&file));
    }

    /// Диск не знает, когда файл появился: номер мог достаться и другому.
    #[test]
    fn a_number_alone_promises_nothing() {
        let born = |born| FileIdentity {
            device: 1,
            number: 2,
            born,
        };
        assert!(born(Some(3)).is_surely(&born(Some(3))));
        assert!(!born(Some(3)).is_surely(&born(Some(4))));
        assert!(!born(None).is_surely(&born(None)));
    }
}
