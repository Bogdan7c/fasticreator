//! Приметы файла: который это файл, какого он размера и когда менялся. По ним, не читая содержимого, узнают, что с прошлого взгляда
//! его кто-то записал.
use std::{
    fs::{self, File, Metadata},
    hash::{DefaultHasher, Hash, Hasher},
    io::{Read, Seek as _, SeekFrom},
    path::Path,
    time::SystemTime,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    size: u64,
    modified: Option<SystemTime>,
    /// Устройство, номер файла на нём и время, которого программы не подделывают.
    #[cfg(unix)]
    place: (u64, u64, i64, i64),
}

impl FileStamp {
    pub fn of(file: &Metadata) -> Self {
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

    /// Те же приметы одной строкой: ими меняются тот, кто файл видел, и тот, кто за него возьмётся. Разбирать её незачем, только сравнить.
    pub fn written_out(&self) -> String {
        let since = |time: SystemTime| time.duration_since(SystemTime::UNIX_EPOCH);
        let modified = self.modified.and_then(|time| since(time).ok());
        let own = format!("{}/{:?}", self.size, modified.map(|own| own.as_nanos()));
        #[cfg(unix)]
        let own = format!("{own}/{:?}", self.place);
        own
    }

    /// На каком устройстве лежит файл. `None` — система этого не говорит.
    pub const fn device(&self) -> Option<u64> {
        #[cfg(unix)]
        return Some(self.place.0);
        #[cfg(not(unix))]
        None
    }

    /// Приметы того, что лежит там сейчас. `None` — файла нет или диск о нём не говорит.
    pub fn at(path: &Path) -> Option<Self> {
        fs::metadata(path).ok().as_ref().map(Self::of)
    }
}

/// Приметы содержимого, где бы файл ни лежал: переехавший — тот же, а другой под прежним именем — нет. Прочесть гигабайты целиком слишком долго, поэтому берут размер и
/// куски, разбросанные по всей длине: у двух разных роликов вместе они не совпадают.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentMark {
    size: u64,
    pieces: u64,
}

impl ContentMark {
    /// Не настройка: меньше — чужой ролик однажды примут за свой, больше — дольше читать, а узнают не лучше. Шестнадцати довольно: у двух снятых роликов различаются и размер, и каждый кусок, а
    /// подделать файл так, чтобы сошлось всё, можно только нарочно, и потеряет от этого сам подделавший.
    const PIECES: u64 = 16;
    const PIECE: u64 = 64 * 1024;

    /// Ходит на диск. `None` — файл не прочесть.
    pub fn at(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let size = file.metadata().ok()?.len();
        let last = size.saturating_sub(Self::PIECE);
        let mut hasher = DefaultHasher::new();
        let mut piece = Vec::new();
        for number in 0..Self::PIECES {
            let start = last / (Self::PIECES - 1) * number;
            // Последний кусок кончается вместе с файлом.
            let start = if number + 1 == Self::PIECES {
                last
            } else {
                start
            };
            file.seek(SeekFrom::Start(start)).ok()?;
            piece.clear();
            let mut read = Read::by_ref(&mut file).take(Self::PIECE);
            read.read_to_end(&mut piece).ok()?;
            piece.hash(&mut hasher);
        }
        Some(Self {
            size,
            pieces: hasher.finish(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    /// Переехавший файл узнают, а в другом видят другое, даже если размер у них один и разнятся они одним местом.
    #[test]
    fn a_moved_file_is_the_same_and_another_one_is_not() {
        let folder = TempDir::new("content-mark");
        let film: Vec<u8> = (0..3_000_000_u32).map(|at| (at % 251) as u8).collect();
        let write = |name: &str, bytes: &[u8]| {
            let path = folder.file(name);
            fs::write(&path, bytes).unwrap();
            path
        };
        let first = ContentMark::at(&write("a.mkv", &film)).unwrap();
        assert_eq!(ContentMark::at(&write("b.mkv", &film)), Some(first));
        for place in [0, 1_500_000, film.len() - 1] {
            // Кусок целиком: так отличаются и два кадра одного ролика.
            let mut other = film.clone();
            let end = (place + 200_000).min(film.len());
            other[place.saturating_sub(1)..end].fill(7);
            assert_ne!(ContentMark::at(&write("c.mkv", &other)), Some(first));
        }
        let short = ContentMark::at(&write("d.mkv", &film[..100]));
        assert!(short.is_some() && short != Some(first));
        assert_eq!(ContentMark::at(&folder.file("nowhere")), None);
    }
}
