//! Отпечаток файла проекта: по нему видно, лежит ли на диске то самое, что мы прочли или записали.
//!
//! Судят по содержимому, а не по времени и размеру: их легко подделать нечаянно, а облачная папка и копирование меняют время у
//! прежнего содержимого.
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
    fmt,
    fs::{self, File, Metadata},
    io::{self, ErrorKind, Read as _},
    path::Path,
    time::SystemTime,
};

/// Столько читают за раз.
const PIECE: usize = 1 << 16;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePrint([u8; 32]);

impl FilePrint {
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// Что лежит в файле. `None` — файла нет.
    pub fn on_disk(path: &Path) -> io::Result<Option<Self>> {
        Ok(Found::at(path)?.map(|found| found.print))
    }
}

/// Файл, прочитанный целиком. Пока его читали, на его место могли положить другой: перед тем как на прочитанное положиться, об
/// этом спрашивают [`Self::is_still_at`].
pub(super) struct Found {
    pub print: FilePrint,
    stamp: Stamp,
}

impl Found {
    /// `None` — файла нет.
    pub fn at(path: &Path) -> io::Result<Option<Self>> {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        // Приметы берут до чтения: перепишут файл прямо под нами — время у него станет другим.
        let stamp = Stamp::of(&file.metadata()?);
        let (mut digest, mut piece) = (Sha256::new(), vec![0; PIECE]);
        loop {
            match file.read(&mut piece) {
                Ok(0) => break,
                Ok(read) => digest.update(&piece[..read]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        let print = FilePrint(digest.finalize().into());
        Ok(Some(Self { print, stamp }))
    }

    /// Тот ли самый файл лежит там и теперь. Отвечает сразу, содержимого не читая.
    pub fn is_still_at(&self, path: &Path) -> bool {
        fs::metadata(path).is_ok_and(|now| Stamp::of(&now) == self.stamp)
    }
}

/// Приметы файла: который это файл, какого он размера и когда менялся.
#[derive(PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
    /// Устройство, номер файла на нём и время, которого программы не подделывают.
    #[cfg(unix)]
    place: (u64, u64, i64, i64),
}

impl Stamp {
    fn of(file: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Self {
            size: file.len(),
            // Диск времени может и не знать: тогда судят по остальному.
            modified: file.modified().ok(),
            #[cfg(unix)]
            place: (file.dev(), file.ino(), file.ctime(), file.ctime_nsec()),
        }
    }
}

impl fmt::Debug for FilePrint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [first, second, third, fourth, ..] = self.0;
        write!(
            f,
            "FilePrint({first:02x}{second:02x}{third:02x}{fourth:02x}…)"
        )
    }
}
