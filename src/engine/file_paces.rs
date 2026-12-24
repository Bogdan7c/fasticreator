//! С каким трудом этот компьютер разбирает файлы. По этим числам видно, кому нужна лёгкая копия.
//!
//! Меряет помощник, поэтому итоги лежат на диске, по записи на файл. Другой файл с тем же именем,
//! другая видеокарта или драйвер — и мерить надо заново.
use super::cache_folder::cache_folder;
use media_engine::proxies::{FilePace, file_mark};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

const FOLDER: &str = "file-paces";
/// Растёт, когда прежние замеры больше нельзя сравнивать с новыми.
const VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileNote {
    Takes(FilePace),
    /// Картинка, слишком короткое видео или видео с прозрачностью: копия ему не поможет.
    NeedsNoProxy,
}

#[derive(Serialize, Deserialize)]
struct Record {
    version: u32,
    card: String,
    /// Микросекунды на разбор кадра и сколько кадр виден. Нет — копия файлу не поможет.
    pace: Option<(u64, u64)>,
}

#[derive(Debug, Clone)]
pub(crate) struct FilePaces {
    folder: PathBuf,
    card: String,
    /// Прочитанное с диска. `None` — этот файл ещё не меряли.
    known: HashMap<PathBuf, Option<FileNote>>,
}

impl FilePaces {
    pub(crate) fn of_card(card: &str) -> Self {
        Self::within(cache_folder(FOLDER), card)
    }

    pub(crate) fn within(folder: PathBuf, card: &str) -> Self {
        Self {
            folder,
            card: card.to_owned(),
            known: HashMap::new(),
        }
    }

    pub(crate) fn of(&mut self, file: &Path) -> Option<FileNote> {
        if let Some(note) = self.known.get(file) {
            return *note;
        }
        let note = self.read(file);
        self.known.insert(file.to_owned(), note);
        note
    }

    /// Другой процесс померил файл.
    pub(crate) fn refresh(&mut self, file: &Path) {
        self.known.remove(file);
    }

    pub(crate) fn forget(&mut self) {
        self.known.clear();
    }

    pub(crate) fn remember(&mut self, file: &Path, note: FileNote) -> io::Result<()> {
        self.known.insert(file.to_owned(), Some(note));
        let Some(target) = self.place(file) else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let micros = |time: Duration| time.as_micros() as u64;
        let record = Record {
            version: VERSION,
            card: self.card.clone(),
            pace: match note {
                FileNote::Takes(pace) => Some((micros(pace.takes), micros(pace.frame))),
                FileNote::NeedsNoProxy => None,
            },
        };
        fs::create_dir_all(&self.folder)?;
        let unfinished = target.with_extension(format!("{}.part", std::process::id()));
        fs::write(&unfinished, serde_json::to_vec(&record)?)?;
        fs::rename(unfinished, target)
    }

    fn place(&self, file: &Path) -> Option<PathBuf> {
        let mark = file_mark(file)?;
        Some(self.folder.join(format!("{mark:016x}.json")))
    }

    /// Чужая карта, прежняя версия и битая запись значат одно: мерить надо заново.
    fn read(&self, file: &Path) -> Option<FileNote> {
        let record: Record = serde_json::from_slice(&fs::read(self.place(file)?).ok()?).ok()?;
        if record.version != VERSION || record.card != self.card {
            return None;
        }
        Some(match record.pace {
            None => FileNote::NeedsNoProxy,
            Some((takes, frame)) => FileNote::Takes(FilePace {
                takes: Duration::from_micros(takes),
                frame: Duration::from_micros(frame),
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn the_window_learns_what_the_helper_measured_until_the_file_changes() {
        let home = TempDir::new("file-paces");
        let file = home.path().join("clip.mov");
        fs::write(&file, "one").unwrap();
        let open = |card: &str| FilePaces::within(home.path().join("paces"), card);
        let mut window = open("Radeon");
        assert_eq!(window.of(&file), None);
        let note = FileNote::Takes(FilePace {
            takes: Duration::from_micros(14_200),
            frame: Duration::from_micros(41_708),
        });
        open("Radeon").remember(&file, note).unwrap();
        assert_eq!(window.of(&file), None);
        window.refresh(&file);
        assert_eq!(window.of(&file), Some(note));
        assert_eq!(open("GeForce").of(&file), None);
        fs::write(&file, "another").unwrap();
        window.forget();
        assert_eq!(window.of(&file), None);
        window.remember(&file, FileNote::NeedsNoProxy).unwrap();
        assert_eq!(open("Radeon").of(&file), Some(FileNote::NeedsNoProxy));
        assert!(window.remember(Path::new("/nonexistent"), note).is_err());
    }
}
