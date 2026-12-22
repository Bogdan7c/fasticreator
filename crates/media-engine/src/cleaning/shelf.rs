//! Очищенный звук на диске. У каждого файла своя папка, у каждой минуты свой файл.
//!
//! Имя папки зависит от пути, размера и времени изменения исходника и от версии сети: после
//! любой перемены старые куски просто перестают находиться и со временем удаляются.
use super::{PIECE, Piece, SEAM};
use crate::{
    error::{EngineError, Result},
    timeline::VoiceFile,
};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// По началу файла видно, что это наш кусок.
const MARK: [u8; 4] = *b"FCV1";
const SAMPLE_BYTES: u64 = size_of::<f32>() as u64;
/// Метка и число каналов. Дальше отсчёты `f32` вперемежку по каналам.
const HEADER_BYTES: u64 = 8;
/// Файл, время изменения которого говорит, когда папка понадобилась в последний раз.
const USED_MARK: &str = "used";
/// Папку, которая нужна была недавно, не удаляют: её может читать идущий экспорт.
const RECENT: Duration = Duration::from_secs(24 * 60 * 60);

/// Очищенный звук одной минуты.
pub(super) struct CleanPiece {
    /// Один канал хранится и тогда, когда у монтажа их два, но звучат они одинаково.
    pub(super) channels: u32,
    pub(super) samples: Vec<f32>,
}

/// Папка с кусками одного файла.
pub(super) struct VoiceFolder(PathBuf);

impl VoiceFolder {
    pub(super) fn of(voice: &VoiceFile) -> Result<Self> {
        let about =
            fs::metadata(&voice.source).map_err(|error| EngineError::open(&voice.source, error))?;
        let changed = about
            .modified()
            .ok()
            .and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok())
            .unwrap_or_default();
        let mut name = Fingerprint::default();
        name.add(voice.source.as_os_str().as_encoded_bytes());
        name.add(&about.len().to_le_bytes());
        name.add(&changed.as_nanos().to_le_bytes());
        name.add(&voice.channels.to_le_bytes());
        name.add(&neural::voice::VERSION.to_le_bytes());
        let folder = voice.shelf.folder().join(format!("{:016x}", name.0));
        Ok(Self(folder))
    }

    fn path(&self, piece: Piece) -> PathBuf {
        self.0.join(format!("{:06}", piece.0))
    }

    pub(super) fn has(&self, piece: Piece) -> bool {
        self.path(piece).is_file()
    }

    /// Создаёт папку и отмечает, что она снова понадобилась.
    pub(super) fn claim(&self) -> Result<()> {
        fs::create_dir_all(&self.0)
            .and_then(|()| fs::write(self.0.join(USED_MARK), []))
            .map_err(|error| self.failure(error))
    }

    /// Кладёт кусок на место целиком или никак: читатель недописанного не увидит.
    pub(super) fn write(&self, piece: Piece, clean: &CleanPiece) -> Result<()> {
        let draft = self
            .0
            .join(format!("{:06}.{}.draft", piece.0, std::process::id()));
        let written =
            write_piece(&draft, clean).and_then(|()| fs::rename(&draft, self.path(piece)));
        written.map_err(|error| {
            // Черновик мог и не появиться: главная причина уже известна.
            let _ = fs::remove_file(&draft);
            self.failure(error)
        })
    }

    /// Открывает готовый кусок. `None`: его ещё нет.
    pub(super) fn open(&self, piece: Piece) -> Option<OpenPiece> {
        let path = self.path(piece);
        match OpenPiece::open(&path) {
            Ok(open) => Some(open),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                eprintln!("Кусок чистого звука {} испорчен: {error}", path.display());
                // Без него звучит исходник, а при следующей надобности кусок посчитают заново.
                if let Err(error) = fs::remove_file(&path) {
                    eprintln!("Убрать его не удалось: {error}");
                }
                None
            }
        }
    }

    fn failure(&self, reason: impl std::fmt::Display) -> EngineError {
        EngineError::Output {
            path: self.0.clone(),
            reason: reason.to_string(),
        }
    }
}

fn write_piece(path: &Path, clean: &CleanPiece) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(&MARK)?;
    file.write_all(&clean.channels.to_le_bytes())?;
    file.write_all(bytemuck::cast_slice(&clean.samples))
}

/// Открытый кусок. Удаление файла ему не мешает.
pub(super) struct OpenPiece {
    file: File,
    channels: usize,
    /// Отсчётов во всех каналах вместе. За ними звука в исходнике нет.
    length: u64,
}

impl OpenPiece {
    fn open(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let mut header = [0; HEADER_BYTES as usize];
        file.read_exact(&mut header)?;
        let [a, b, c, d, channels @ ..] = header;
        let channels = u32::from_le_bytes(channels);
        if [a, b, c, d] != MARK || !(1..=2).contains(&channels) {
            return Err(io::Error::other("незнакомый заголовок"));
        }
        Ok(Self {
            length: (file.metadata()?.len() - HEADER_BYTES) / SAMPLE_BYTES,
            channels: channels as usize,
            file,
        })
    }

    /// Заполняет `target` звуком в `channels` каналов, начиная с отсчёта `from` внутри куска.
    pub(super) fn read(&self, from: i64, channels: usize, target: &mut [f32]) -> io::Result<()> {
        debug_assert!((0..PIECE + SEAM).contains(&from));
        let first = from.unsigned_abs() * self.channels as u64;
        let wanted = target.len() / channels * self.channels;
        let ready = self.length.saturating_sub(first).min(wanted as u64) as usize;
        let mut stored = vec![0.0_f32; wanted];
        self.file.read_exact_at(
            bytemuck::cast_slice_mut(&mut stored[..ready]),
            HEADER_BYTES + first * SAMPLE_BYTES,
        )?;
        let moments = target.chunks_exact_mut(channels);
        for (moment, stored) in moments.zip(stored.chunks_exact(self.channels)) {
            for (channel, sample) in moment.iter_mut().enumerate() {
                *sample = stored[channel.min(self.channels - 1)];
            }
        }
        Ok(())
    }
}

/// Отпечаток FNV-1a. Стандартный хеш не годится: он вправе смениться с новой версией Rust.
struct Fingerprint(u64);

impl Default for Fingerprint {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fingerprint {
    fn add(&mut self, bytes: &[u8]) {
        // Длина отделяет соседние части друг от друга.
        for byte in (bytes.len() as u64).to_le_bytes().iter().chain(bytes) {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Удаляет давно не нужные папки, пока все вместе не уместятся в `limit` байт.
pub(super) fn tidy(shelf: &Path, limit: u64) -> io::Result<()> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(shelf)? {
        let folder = entry?.path();
        // Чужого в этой папке быть не должно, но удаляем только то, что точно наше.
        if !is_ours(&folder) {
            continue;
        }
        let mut bytes = 0;
        for piece in fs::read_dir(&folder)? {
            bytes += piece?.metadata()?.len();
        }
        let used = fs::metadata(folder.join(USED_MARK)).and_then(|mark| mark.modified());
        folders.push((used.unwrap_or(SystemTime::UNIX_EPOCH), bytes, folder));
    }
    let mut total: u64 = folders.iter().map(|(_, bytes, _)| bytes).sum();
    folders.sort_unstable();
    for (used, bytes, folder) in folders {
        let is_recent = used.elapsed().map_or(true, |age| age < RECENT);
        if total <= limit || is_recent {
            break;
        }
        fs::remove_dir_all(&folder)?;
        total -= bytes;
    }
    Ok(())
}

fn is_ours(folder: &Path) -> bool {
    let name = folder.file_name().and_then(|name| name.to_str());
    folder.is_dir()
        && name.is_some_and(|name| {
            name.len() == 16 && name.bytes().all(|letter| letter.is_ascii_hexdigit())
        })
}

#[cfg(test)]
#[path = "shelf_tests.rs"]
mod tests;
