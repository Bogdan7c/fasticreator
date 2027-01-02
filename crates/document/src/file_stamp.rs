//! Приметы файла: который это файл, какого он размера и когда менялся. По ним, не читая содержимого, узнают, что с прошлого взгляда
//! его кто-то записал.
use sha2::{Digest as _, Sha256};
use std::{
    fmt,
    fs::{self, File, Metadata},
    io::{Read, Seek as _, SeekFrom},
    path::Path,
    str::FromStr,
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
        crate::disk::metadata(path).ok().as_ref().map(Self::of)
    }
}

/// Приметы содержимого, где бы файл ни лежал: переехавший — тот же, а другой под прежним именем — нет. Прочесть гигабайты целиком слишком долго, поэтому берут размер и
/// куски, разбросанные по всей длине: у двух разных роликов вместе они не совпадают.
///
/// Записывают её одной строкой, `размер-отпечаток`: она лежит в файле проекта и на другом компьютере должна выйти той же.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentMark {
    size: u64,
    /// Начало SHA-256 всех кусков подряд.
    pieces: u128,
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
        let mut digest = Sha256::new();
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
            digest.update(&piece);
        }
        let digest = digest.finalize();
        let (start, _) = digest.split_first_chunk()?;
        Some(Self {
            size,
            pieces: u128::from_be_bytes(*start),
        })
    }

    /// То же ли содержимое у этого файла. Почти всегда отвечает размер, и тогда файла не открывают. `None` — его не прочесть.
    pub fn is_in(self, path: &Path) -> Option<bool> {
        let size = fs::metadata(path).ok()?.len();
        if size != self.size {
            return Some(false);
        }
        Self::at(path).map(|now| now == self)
    }

    /// Сколько байтов в файле.
    pub const fn size(self) -> u64 {
        self.size
    }
}

impl fmt::Display for ContentMark {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(to, "{}-{:032x}", self.size, self.pieces)
    }
}

/// По этой строке узнают содержимое и в файле проекта, поэтому другой она не станет.
impl essence::Essence for ContentMark {
    fn tell(&self, words: &mut essence::Words<'_>) {
        words.text(&self.to_string());
    }
}

/// Строка записана не так, как её пишет [`ContentMark`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAMark;

impl FromStr for ContentMark {
    type Err = NotAMark;

    fn from_str(text: &str) -> Result<Self, NotAMark> {
        let (size, pieces) = text.split_once('-').ok_or(NotAMark)?;
        let mark = Self {
            size: size.parse().map_err(|_| NotAMark)?,
            pieces: u128::from_str_radix(pieces, 16).map_err(|_| NotAMark)?,
        };
        // Одна и та же примета пишется одним способом: строки сравнивают и без разбора.
        (mark.to_string() == text).then_some(mark).ok_or(NotAMark)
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
        let moved = write("b.mkv", &film);
        assert_eq!(ContentMark::at(&moved), Some(first));
        assert_eq!(first.is_in(&moved), Some(true));
        for place in [0, 1_500_000, film.len() - 1] {
            // Кусок целиком: так отличаются и два кадра одного ролика.
            let mut other = film.clone();
            let end = (place + 200_000).min(film.len());
            other[place.saturating_sub(1)..end].fill(7);
            let other = write("c.mkv", &other);
            assert_ne!(ContentMark::at(&other), Some(first));
            assert_eq!(first.is_in(&other), Some(false));
        }
        let short = ContentMark::at(&write("d.mkv", &film[..100]));
        assert!(short.is_some() && short != Some(first));
        assert_eq!(first.is_in(&write("d.mkv", &film[..100])), Some(false));
        assert_eq!(ContentMark::at(&folder.file("nowhere")), None);
        assert_eq!(first.is_in(&folder.file("nowhere")), None);
        assert_eq!(first.size(), film.len() as u64);
        assert_eq!(first.to_string().parse(), Ok(first));
    }

    /// Примета переживает и программу, и компьютер: эта строка уже лежит в файлах проектов.
    #[test]
    fn a_mark_is_written_the_same_for_ever() {
        let folder = TempDir::new("content-mark-text");
        let path = folder.file("a.mkv");
        fs::write(&path, b"Fasticreator").unwrap();
        let written = "12-e804173afbc3090c65775b7d9b34850c";
        assert_eq!(ContentMark::at(&path).unwrap().to_string(), written);
        for wrong in [
            "",
            "12",
            "12-",
            "-1",
            "12-zz",
            "012-e804173afbc3090c65775b7d9b34850c",
        ] {
            assert_eq!(wrong.parse::<ContentMark>(), Err(NotAMark), "{wrong}");
        }
    }
}
