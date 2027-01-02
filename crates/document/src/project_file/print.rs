//! Отпечаток файла проекта: по нему видно, лежит ли на диске то самое, что мы прочли или записали.
//!
//! Судят по содержимому, а не по времени и размеру: их легко подделать нечаянно, а облачная папка и копирование меняют время у
//! прежнего содержимого.
use crate::disk;
use crate::file_stamp::FileStamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
    fmt,
    io::{self, ErrorKind, Read as _},
    path::Path,
};

/// Столько читают за раз.
const PIECE: usize = 1 << 16;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePrint([u8; 32]);

impl FilePrint {
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// Он же числом: первая его половина.
    pub(super) fn number(self) -> u128 {
        let [half, _] = self.0.as_chunks::<16>().0 else {
            unreachable!("в отпечатке ровно две половины");
        };
        u128::from_be_bytes(*half)
    }

    /// Что лежит в файле. `None` — файла нет.
    pub fn on_disk(path: &Path) -> io::Result<Option<Self>> {
        Ok(Found::at(path)?.map(|found| found.print))
    }
}

/// Файл, прочитанный целиком. Пока его читали, на его место могли положить другой: перед тем как на прочитанное положиться, об
/// этом спрашивают [`Self::is_still_at`].
#[derive(Debug)]
pub struct Found {
    pub print: FilePrint,
    stamp: FileStamp,
}

impl Found {
    /// `None` — файла нет.
    pub fn at(path: &Path) -> io::Result<Option<Self>> {
        let mut file = match disk::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        // Приметы берут до чтения: перепишут файл прямо под нами — время у него станет другим.
        let stamp = FileStamp::of(&file.metadata()?);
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
        FileStamp::at(path) == Some(self.stamp)
    }
}

/// Все 32 байта шестнадцатеричными цифрами: таким отпечаток сравнивают с посчитанным чужой программой.
impl fmt::Display for FilePrint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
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
