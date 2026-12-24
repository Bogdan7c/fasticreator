//! Как быстро эта видеокарта прибавляет детали. Меряется по первой же работе, поэтому сколько ждать точную сеть, известно
//! ещё до того, как её включили.
use super::cache_folder::cache_folder;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf, time::Duration};

const FOLDER: &str = "detail-pace";
const FILE: &str = "pace.json";
/// Растёт, когда прежние замеры больше нельзя сравнивать с новыми.
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Record {
    version: u32,
    card: String,
    measured: Measured,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct Measured {
    /// Секунд на единицу труда, см. `DetailLook::effort`.
    work: f64,
    /// Секунд на запуск каждого куска.
    start: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DetailPace {
    folder: PathBuf,
    card: String,
    /// `None` — ещё не мерили.
    measured: Option<Measured>,
}

impl DetailPace {
    /// Замер для видеокарты `card`: её название вместе с драйвером.
    pub(crate) fn of_card(card: &str) -> Self {
        Self::within(cache_folder(FOLDER), card)
    }

    pub(crate) fn within(folder: PathBuf, card: &str) -> Self {
        // Чужая карта, прежняя версия и битый файл значат одно: мерить надо заново.
        let measured = fs::read(folder.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok())
            .filter(|record| record.version == VERSION && record.card == card)
            .map(|record| record.measured);
        Self {
            folder,
            card: card.to_owned(),
            measured,
        }
    }

    /// Запоминает, сколько занял кусок: сам труд `effort` и запуск.
    pub(crate) fn learn(&mut self, effort: f64, work: Duration, start: Duration) {
        let Some(measured) = self.guess(effort, work, start) else {
            return;
        };
        if let Err(error) = self.write(measured) {
            // До перезапуска замер всё равно известен.
            eprintln!("Скорость прибавления деталей не записана: {error}");
        }
    }

    /// То же по куску, который ещё не кончился: на диск такой замер не пишут.
    pub(crate) fn guess(
        &mut self,
        effort: f64,
        work: Duration,
        start: Duration,
    ) -> Option<Measured> {
        let seconds = work.as_secs_f64() / effort;
        if !seconds.is_finite() || seconds <= 0.0 {
            return None;
        }
        let measured = Measured {
            work: seconds,
            start: start.as_secs_f64(),
        };
        self.measured = Some(measured);
        Some(measured)
    }

    /// Сколько займут `parts` кусков, в каждом труд `effort`.
    pub(crate) fn wait(&self, effort: f64, parts: f64) -> Option<Duration> {
        let Measured { work, start } = self.measured?;
        // Нелепое число из файла обещанием не становится.
        Duration::try_from_secs_f64((work * effort + start) * parts).ok()
    }

    fn write(&self, measured: Measured) -> io::Result<()> {
        let record = Record {
            version: VERSION,
            card: self.card.clone(),
            measured,
        };
        fs::create_dir_all(&self.folder)?;
        let target = self.folder.join(FILE);
        let unfinished = target.with_extension(format!("{}.part", std::process::id()));
        fs::write(&unfinished, serde_json::to_vec(&record)?)?;
        fs::rename(unfinished, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn a_measured_pace_outlives_the_program_but_not_the_card() {
        let home = TempDir::new("detail-pace");
        let open = |card: &str| DetailPace::within(home.path().join("pace"), card);
        let mut pace = open("Radeon");
        assert_eq!(pace.wait(10.0, 1.0), None, "не мерили — не обещаем");
        pace.learn(4.0, Duration::from_secs(8), Duration::from_secs(3));
        // Две секунды на единицу и три на запуск каждого куска.
        assert_eq!(pace.wait(10.0, 2.0), Some(Duration::from_secs(46)));
        assert_eq!(open("Radeon"), pace);
        assert_eq!(open("GeForce").wait(10.0, 1.0), None);
        // Пустая работа ничего не говорит о скорости.
        pace.learn(0.0, Duration::from_secs(8), Duration::ZERO);
        assert_eq!(pace.wait(10.0, 2.0), Some(Duration::from_secs(46)));
        fs::write(home.path().join("pace").join(FILE), "{").unwrap();
        assert_eq!(open("Radeon").wait(10.0, 1.0), None);
    }
}
