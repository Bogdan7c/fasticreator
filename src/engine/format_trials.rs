//! Что известно о форматах готовых кадров на этой видеокарте: какие работают и как быстро.
//!
//! Пробу делает отдельный процесс, поэтому итоги лежат на диске, по файлу на формат. Другая
//! видеокарта или драйвер — другие итоги.
use super::cache_folder::cache_folder;
use media_engine::films::{FilmFormat, FilmTrial};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const FOLDER: &str = "video-formats";
/// Растёт, когда прежние замеры больше нельзя сравнивать с новыми.
const VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Works(FilmTrial),
    /// Видеокарта с форматом не справилась.
    Fails,
}

#[derive(Serialize, Deserialize)]
struct Record {
    version: u32,
    card: String,
    verdict: Verdict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatTrials {
    folder: PathBuf,
    card: String,
    /// В порядке [`FilmFormat::ALL`]. `None` — ещё не пробовали.
    known: [Option<Verdict>; FilmFormat::ALL.len()],
}

impl FormatTrials {
    /// Итоги для видеокарты `card`: её название вместе с драйвером.
    pub(crate) fn of_card(card: &str) -> Self {
        Self::within(cache_folder(FOLDER), card)
    }

    pub(crate) fn within(folder: PathBuf, card: &str) -> Self {
        let known = FilmFormat::ALL.map(|format| read(&folder, card, format));
        Self {
            folder,
            card: card.to_owned(),
            known,
        }
    }

    pub fn of(&self, format: FilmFormat) -> Option<Verdict> {
        self.known[place(format)]
    }

    /// Ни один формат ещё не пробовали.
    pub fn is_blank(&self) -> bool {
        self.known.iter().all(Option::is_none)
    }

    /// Первый формат, который не подвёл. Непробованному верим.
    pub fn best(&self) -> FilmFormat {
        let fits = |format: &FilmFormat| self.of(*format) != Some(Verdict::Fails);
        // Подвели все: значит, дело не в формате, и причину назовёт сама работа.
        FilmFormat::ALL.into_iter().find(fits).unwrap_or_default()
    }

    /// Запоминает итог и здесь, и на диске.
    pub(crate) fn remember(&mut self, format: FilmFormat, verdict: Verdict) {
        self.known[place(format)] = Some(verdict);
        if let Err(error) = self.write(format, verdict) {
            // До перезапуска итог всё равно известен.
            eprintln!("Замер формата {} не записан: {error}", format.key());
        }
    }

    /// Перечитывает итог, который записал другой процесс.
    pub(crate) fn refresh(&mut self, format: FilmFormat) {
        self.known[place(format)] = read(&self.folder, &self.card, format);
    }

    fn write(&self, format: FilmFormat, verdict: Verdict) -> io::Result<()> {
        let record = Record {
            version: VERSION,
            card: self.card.clone(),
            verdict,
        };
        fs::create_dir_all(&self.folder)?;
        let target = file(&self.folder, format);
        let unfinished = target.with_extension(format!("{}.part", std::process::id()));
        fs::write(&unfinished, serde_json::to_vec(&record)?)?;
        fs::rename(unfinished, target)
    }
}

fn place(format: FilmFormat) -> usize {
    let mut all = FilmFormat::ALL.into_iter();
    // В списке стоят все форматы: это проверяет движок.
    all.position(|one| one == format).unwrap_or_default()
}

fn file(folder: &Path, format: FilmFormat) -> PathBuf {
    folder.join(format!("{}.json", format.key()))
}

/// Чужая карта, прежняя версия и битый файл значат одно: пробовать надо заново.
fn read(folder: &Path, card: &str, format: FilmFormat) -> Option<Verdict> {
    let bytes = fs::read(file(folder, format)).ok()?;
    let record: Record = serde_json::from_slice(&bytes).ok()?;
    (record.version == VERSION && record.card == card).then_some(record.verdict)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::time::Duration;

    pub(crate) const TRIAL: FilmTrial = FilmTrial {
        frame_bytes: 170_000,
        write: Duration::from_micros(4000),
        read: Duration::from_micros(1500),
    };

    #[test]
    fn a_verdict_outlives_the_process_but_not_the_card() {
        let home = TempDir::new("format-trials");
        let open = |card: &str| FormatTrials::within(home.path().join("trials"), card);
        let mut window = open("Radeon");
        assert!(window.is_blank());
        assert_eq!(window.best(), FilmFormat::Hevc, "непробованному верим");
        // Помощник работает в своём процессе и со своей копией.
        open("Radeon").remember(FilmFormat::Av1, Verdict::Works(TRIAL));
        assert_eq!(window.of(FilmFormat::Av1), None);
        window.refresh(FilmFormat::Av1);
        assert_eq!(window.of(FilmFormat::Av1), Some(Verdict::Works(TRIAL)));
        window.remember(FilmFormat::Hevc, Verdict::Fails);
        assert_eq!(window.best(), FilmFormat::Av1);
        assert_eq!(open("Radeon"), window);
        assert!(open("GeForce").is_blank());
        fs::write(file(&home.path().join("trials"), FilmFormat::Av1), "{").unwrap();
        assert_eq!(open("Radeon").of(FilmFormat::Av1), None);
    }

    #[test]
    fn when_nothing_works_the_usual_format_names_the_reason() {
        let home = TempDir::new("format-trials-none");
        let mut trials = FormatTrials::within(home.path().to_owned(), "card");
        for format in FilmFormat::ALL {
            trials.remember(format, Verdict::Fails);
        }
        assert_eq!(trials.best(), FilmFormat::default());
    }
}
