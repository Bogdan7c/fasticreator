//! Отпечаток файла проекта: по нему видно, лежит ли на диске то самое, что мы прочли или записали.
//!
//! Судят по содержимому, а не по времени и размеру: их легко подделать нечаянно, а облачная папка и копирование меняют время у
//! прежнего содержимого.
use sha2::{Digest as _, Sha256};
use std::{
    fmt,
    fs::File,
    io::{self, ErrorKind, Read as _},
    path::Path,
};

/// Столько читают за раз.
const PIECE: usize = 1 << 16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FilePrint([u8; 32]);

impl FilePrint {
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// `None` — файла нет.
    pub fn on_disk(path: &Path) -> io::Result<Option<Self>> {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let (mut digest, mut piece) = (Sha256::new(), vec![0; PIECE]);
        loop {
            match file.read(&mut piece) {
                Ok(0) => return Ok(Some(Self(digest.finalize().into()))),
                Ok(read) => digest.update(&piece[..read]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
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
