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
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

const FOLDER: &str = "video-formats";
/// Растёт, когда прежние замеры больше нельзя сравнивать с новыми. Во второй версии приговор выносит только тот, кто видел отказ кодера: раньше негодным называли и
/// формат, проба которого сорвалась на полном диске или замолчала, и такие записи пробуют заново.
const VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Works(FilmTrial),
    /// Видеокарта с форматом не справилась.
    Fails,
}

/// Проба, которая сорвалась: помощник погиб или замолчал, диск полон. На диск это не ложится и забывается с новой пробой или с перезапуском.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// О формате она не сказала ничего, и ему верят, как непробованному.
    SaysNothing,
    /// Незадолго до неё этим форматом не вышла и настоящая запись. Кто виноват, неизвестно, но сама собой программа возьмёт пока другой.
    AfterLostFilm,
}

#[derive(Serialize, Deserialize)]
struct Record {
    version: u32,
    card: String,
    verdict: Verdict,
}

/// Копия указывает на ту же таблицу: узнал один — знают все, и окно, и службы, и тот, кто отдаёт видеокарту клиентам.
#[derive(Debug, Clone)]
pub struct FormatTrials {
    folder: Arc<Path>,
    card: Arc<str>,
    known: Arc<Mutex<PerFormat>>,
}

/// В порядке [`FilmFormat::ALL`].
type PerFormat = [Known; FilmFormat::ALL.len()];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Known {
    /// `None` — ещё не пробовали.
    verdict: Option<Verdict>,
    /// Чем сорвалась последняя проба.
    broken: Option<Broken>,
}

impl From<Option<Verdict>> for Known {
    fn from(verdict: Option<Verdict>) -> Self {
        Self {
            verdict,
            broken: None,
        }
    }
}

/// Об одной ли видеокарте говорят и одно ли и то же.
impl PartialEq for FormatTrials {
    fn eq(&self, other: &Self) -> bool {
        if Arc::ptr_eq(&self.known, &other.known) {
            return true;
        }
        // Замки берут по одному: порядка у двух таблиц нет.
        let known = *self.known();
        self.card == other.card && self.folder == other.folder && known == *other.known()
    }
}

impl FormatTrials {
    /// Итоги для видеокарты `card`: её название вместе с драйвером.
    pub fn of_card(card: &str) -> Self {
        Self::within(cache_folder(FOLDER), card)
    }

    pub fn within(folder: PathBuf, card: &str) -> Self {
        let known = FilmFormat::ALL.map(|format| read(&folder, card, format).into());
        Self {
            folder: folder.into(),
            card: card.into(),
            known: Arc::new(Mutex::new(known)),
        }
    }

    /// Чьи это записи: название видеокарты вместе с драйвером.
    pub fn card(&self) -> &str {
        &self.card
    }

    fn known(&self) -> MutexGuard<'_, PerFormat> {
        // Запись одного ответа неделима.
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn of(&self, format: FilmFormat) -> Option<Verdict> {
        self.known()[place(format)].verdict
    }

    /// Сорвалась ли последняя проба этого формата. `None` — она что-то ответила, или пробы не было.
    pub fn broken(&self, format: FilmFormat) -> Option<Broken> {
        self.known()[place(format)].broken
    }

    /// Проба сорвалась. Прежний ответ, если он был, остаётся в силе.
    pub fn broke(&self, format: FilmFormat, how: Broken) {
        self.known()[place(format)].broken = Some(how);
    }

    /// Ни один формат ещё не пробовали.
    pub fn is_blank(&self) -> bool {
        self.known().iter().all(|own| own.verdict.is_none())
    }

    /// Первый формат, который не подвёл. Непробованному верим.
    pub fn best(&self) -> FilmFormat {
        let known = *self.known();
        let first = |fits: &dyn Fn(Known) -> bool| {
            let mut all = FilmFormat::ALL.into_iter();
            all.find(|format| fits(known[place(*format)]))
        };
        let may_fit = |own: Known| own.verdict != Some(Verdict::Fails);
        first(&|own| may_fit(own) && own.broken != Some(Broken::AfterLostFilm))
            .or_else(|| first(&may_fit))
            // Подвели все: значит, дело не в формате, и причину назовёт сама работа.
            .unwrap_or_default()
    }

    /// Запоминает итог и здесь, и на диске. Ошибка — на диск он не лёг, и другие программы его не увидят.
    pub fn record(&self, format: FilmFormat, verdict: Verdict) -> io::Result<()> {
        self.known()[place(format)] = Some(verdict).into();
        self.write(format, verdict)
    }

    /// То же, когда ответа на диске никто не ждёт.
    pub fn remember(&self, format: FilmFormat, verdict: Verdict) {
        if let Err(error) = self.record(format, verdict) {
            // До перезапуска итог всё равно известен.
            eprintln!("Замер формата {} не записан: {error}", format.key());
        }
    }

    /// Перечитывает итог, который записал другой процесс.
    pub fn refresh(&self, format: FilmFormat) {
        // Диск читают без замка: окно спрашивает таблицу в каждом кадре.
        let verdict = read(&self.folder, &self.card, format);
        self.known()[place(format)] = verdict.into();
    }

    fn write(&self, format: FilmFormat, verdict: Verdict) -> io::Result<()> {
        let record = Record {
            version: VERSION,
            card: self.card.to_string(),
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
        let window = open("Radeon");
        let lent = window.clone();
        assert!(window.is_blank());
        assert_eq!(window.best(), FilmFormat::Hevc, "непробованному верим");
        // Помощник работает в своём процессе и со своей копией.
        open("Radeon").remember(FilmFormat::Av1, Verdict::Works(TRIAL));
        assert_eq!(window.of(FilmFormat::Av1), None);
        window.refresh(FilmFormat::Av1);
        assert_eq!(window.of(FilmFormat::Av1), Some(Verdict::Works(TRIAL)));
        assert_eq!(
            lent.of(FilmFormat::Av1),
            window.of(FilmFormat::Av1),
            "таблица одна"
        );
        window.remember(FilmFormat::Hevc, Verdict::Fails);
        assert_eq!(window.best(), FilmFormat::Av1);
        assert_eq!(open("Radeon"), window);
        assert!(open("GeForce").is_blank());
        fs::write(file(&home.path().join("trials"), FilmFormat::Av1), "{").unwrap();
        assert_eq!(open("Radeon").of(FilmFormat::Av1), None);
    }

    /// Сорванная проба — не приговор: на диск она не ложится. Но если ею проверяли запись, которая уже не вышла, сама собой программа берёт другой формат, пока не попробует
    /// снова.
    #[test]
    fn a_broken_trial_is_not_a_verdict() {
        let home = TempDir::new("format-trials-broken");
        let open = || FormatTrials::within(home.path().to_owned(), "card");
        let trials = open();
        trials.broke(FilmFormat::Hevc, Broken::SaysNothing);
        assert_eq!(trials.best(), FilmFormat::Hevc);
        trials.broke(FilmFormat::Hevc, Broken::AfterLostFilm);
        assert_eq!(trials.of(FilmFormat::Hevc), None);
        assert_ne!(trials.best(), FilmFormat::Hevc);
        assert_eq!(open().best(), FilmFormat::Hevc, "до перезапуска");
        assert_eq!(open().broken(FilmFormat::Hevc), None);
        trials.remember(FilmFormat::Hevc, Verdict::Works(TRIAL));
        assert_eq!(trials.best(), FilmFormat::Hevc);
        // Сорвалось всё, кроме негодного: негодный всё равно не берут.
        trials.remember(FilmFormat::Hevc, Verdict::Fails);
        for format in FilmFormat::ALL {
            trials.broke(format, Broken::AfterLostFilm);
        }
        let best = trials.best();
        assert_ne!(best, FilmFormat::Hevc);
        assert_eq!(trials.of(best), None);
    }

    /// Прежние версии называли негодным и формат, проба которого просто сорвалась. Такому приговору не верят: формат пробуют заново.
    #[test]
    fn a_verdict_of_an_older_version_does_not_bind() {
        let home = TempDir::new("format-trials-old");
        let old = r#"{"version":1,"card":"card","verdict":"fails"}"#;
        fs::write(file(home.path(), FilmFormat::Hevc), old).unwrap();
        let trials = FormatTrials::within(home.path().to_owned(), "card");
        assert_eq!(trials.of(FilmFormat::Hevc), None);
        assert_eq!(trials.best(), FilmFormat::Hevc);
        let now = old.replace("\"version\":1", &format!("\"version\":{VERSION}"));
        fs::write(file(home.path(), FilmFormat::Hevc), now).unwrap();
        trials.refresh(FilmFormat::Hevc);
        assert_eq!(trials.of(FilmFormat::Hevc), Some(Verdict::Fails));
    }

    #[test]
    fn when_nothing_works_the_usual_format_names_the_reason() {
        let home = TempDir::new("format-trials-none");
        let trials = FormatTrials::within(home.path().to_owned(), "card");
        for format in FilmFormat::ALL {
            trials.remember(format, Verdict::Fails);
        }
        assert_eq!(trials.best(), FilmFormat::default());
    }
}
