//! Что редактор помнит о себе: раздел `[black_box]` файла настроек.
//!
//! Значения по умолчанию берутся из [`recorder::Settings::default`], второй копии здесь нет; свои у редактора только
//! размеры памяти, посчитанные под его частоту записей (см. [`AUTOMATIC_RECORDS`]). Свой ключ один —
//! [`keep_last_seconds`](BlackBoxSettings::keep_last_seconds). В окне настроек есть память, подробность, диск,
//! его место, срок и папка; остальное правят в файле: пороги признаков (`[black_box.triggers]`), сколько
//! держать фрагментов и что делать, когда места нет (`most_fragments`, `when_full`), глубокий захват
//! (`[black_box.captures]`), состав отчёта (`[black_box.package]`), редкие сроки (`[black_box.pace]`).
//! Как раздел читается и пишется (пропущенное — обычное, записываются только отличия) — в `black_box_file.rs`.
//! Нелепое число прижимает к пределу сам рекордер, и страница об этом говорит.

use crate::personal_home::Home;
use recorder::{Captures, Disk, Levels, Memory, Pace, PackageSettings, Settings, Triggers};
use serde::{Deserialize, Serialize};
use std::{num::NonZeroUsize, ops::RangeInclusive, path::PathBuf, time::Duration};
use trace::{Level, Limits};

/// Папка журнала внутри личной папки программы. Не настройка: другое место человек называет целиком.
const USUAL_FOLDER: &str = "diagnostics";

/// Куда журнал пишут, если человек папку не называл.
pub fn usual_folder() -> Option<PathBuf> {
    Home::Own.folder().map(|own| own.join(USUAL_FOLDER))
}

/// Байт в мегабайте этой ручки. Двоичный, как у умолчаний рекордера: иначе 512 МиБ читались бы как «536».
const MEGABYTE: u64 = 1 << 20;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// `memory.records_per_thread`, при котором глубину колец считает редактор: столько, чтобы самый занятый поток помнил
/// всё, что берут кнопка и признаки беды. Любое другое число из файла — выбор человека.
pub const AUTOMATIC_RECORDS: u32 = 0;

// Записей в секунду у самого занятого потока при окне на 60 кадров. Замерено по журналу игры на 30 кадрах: поток
// картинки с длительностями писал 720 в секунду, интерфейс без них — 100. Взято вдвое и с запасом. Это свойство
// программы, а не вкус: другую глубину человек задаёт прямо числом записей.
const EVENT_RECORDS_PER_SECOND: u64 = 250;
const TIMING_RECORDS_PER_SECOND: u64 = 1600;
/// Стольким пишущим потокам сразу обязано хватить отведённой памяти: интерфейс, картинка, звук, открытие файлов,
/// экспорт и фоновые работы. Больше записей на поток означало бы, что кому-то не достанется кольца.
const WRITERS: usize = 8;

const MIB: u64 = 1 << 20;
/// Потолок всех колец. Кольцо берётся, только когда поток начинает писать: с событиями это по 2 МБ на поток, с
/// длительностями — по 12.
const RINGS_BYTES: u64 = 128 * MIB;
/// Минута всех потоков с длительностями — около 180 тысяч записей по 128 байт. Память фрагмента занимается по мере
/// заполнения.
const FRAGMENT_BYTES: u64 = 32 * MIB;
/// Восемь фрагментов — столько, сколько рекордер держит разом.
const PINNED_BYTES: u64 = 8 * FRAGMENT_BYTES;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
// Свои `Serialize` и `Deserialize` — в `black_box_file.rs`; выведенное здесь они зовут как обычные функции.
#[serde(remote = "Self", default, deny_unknown_fields)]
pub struct BlackBoxSettings {
    /// Сколько прошлого берёт кнопка «Keep the last minute», в секундах.
    pub keep_last_seconds: u32,
    pub memory: Memory,
    pub disk: Disk,
    pub triggers: Triggers,
    pub captures: Captures,
    pub package: PackageSettings,
    pub pace: Pace,
}

/// Насколько подробно помнить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    /// По записи на событие жизни.
    Events,
    /// Ещё и длительности: по ним называется причина.
    Timings,
}

impl Default for BlackBoxSettings {
    fn default() -> Self {
        let Settings {
            memory,
            disk,
            triggers,
            captures,
            package,
            pace,
        } = Settings::default();
        Self {
            keep_last_seconds: 60,
            memory: Memory {
                rings_bytes: RINGS_BYTES,
                records_per_thread: AUTOMATIC_RECORDS,
                pinned_bytes: PINNED_BYTES,
                fragment_bytes: FRAGMENT_BYTES,
                ..memory
            },
            disk,
            triggers,
            captures,
            package,
            pace,
        }
    }
}

impl BlackBoxSettings {
    pub const KEEP_LAST_LIMITS: RangeInclusive<u32> = 5..=3600;
    /// Что предлагает окно. Из файла можно задать любое число мегабайт в пределах рекордера.
    pub const DISK_LIMITS_MB: RangeInclusive<u32> = 1..=1_000_000;

    pub fn is_usual(&self) -> bool {
        *self == Self::default()
    }

    /// Настройки для рекордера. `usual_folder` — куда писать на диск, если человек папку не называл.
    pub fn recorder(&self, usual_folder: Option<PathBuf>) -> Settings {
        let mut disk = self.disk.clone();
        disk.folder = disk.folder.or(usual_folder);
        let mut memory = self.memory.clone();
        if memory.records_per_thread == AUTOMATIC_RECORDS {
            memory.records_per_thread = self.fitting_records();
        }
        Settings {
            memory,
            disk,
            triggers: self.triggers.clone(),
            captures: self.captures.clone(),
            package: self.package.clone(),
            pace: self.pace.clone(),
        }
    }

    /// Сколько записей помнить каждому потоку: обещанное кнопкой и признаками время на нынешней подробности, но не
    /// больше, чем [`WRITERS`] таких колец помещаются в `memory.rings_bytes`.
    fn fitting_records(&self) -> u32 {
        let promised = (self.triggers.before + self.triggers.after).max(self.keep_last());
        let sinks = [
            (self.memory.enabled, &self.memory.levels),
            (self.disk.enabled, &self.disk.levels),
        ];
        // Кольца общие: пишется в них самое подробное из того, что просят память и диск.
        let has_timings = sinks
            .into_iter()
            .any(|(is_on, levels)| is_on && levels.deepest() >= Level::Telemetry);
        let rate = if has_timings {
            TIMING_RECORDS_PER_SECOND
        } else {
            EVENT_RECORDS_PER_SECOND
        };
        let wanted = rate.saturating_mul(promised.as_secs());
        let room = records_that_fit(self.memory.rings_bytes);
        u32::try_from(wanted.min(room)).unwrap_or(u32::MAX)
    }

    pub fn keep_last(&self) -> Duration {
        let limits = Self::KEEP_LAST_LIMITS;
        let seconds = self.keep_last_seconds.clamp(*limits.start(), *limits.end());
        Duration::from_secs(seconds.into())
    }

    /// «С длительностями», если хоть одна подсистема пишет их в память.
    pub fn detail(&self) -> Detail {
        if self.memory.levels.deepest() >= Level::Telemetry {
            Detail::Timings
        } else {
            Detail::Events
        }
    }

    /// Выбор в окне ставит один уровень всем подсистемам обоих приёмников.
    pub fn set_detail(&mut self, detail: Detail) {
        let level = match detail {
            Detail::Events => Level::Events,
            Detail::Timings => Level::Telemetry,
        };
        self.memory.levels = Levels::everywhere(level);
        self.disk.levels = Levels::everywhere(level);
    }

    pub fn disk_quota_mb(&self) -> u32 {
        u32::try_from(self.disk.quota_bytes / MEGABYTE).unwrap_or(u32::MAX)
    }

    /// То же число не переписывается: в файле могло стоять не кратное мегабайту.
    pub fn set_disk_quota_mb(&mut self, megabytes: u32) {
        if megabytes != self.disk_quota_mb() {
            self.disk.quota_bytes = u64::from(megabytes) * MEGABYTE;
        }
    }

    /// Сколько дней держать файлы. `None` — пока есть место.
    pub fn keep_days(&self) -> Option<u64> {
        let kept = self.disk.keep_for?;
        Some(kept.as_secs() / DAY.as_secs())
    }

    pub fn set_keep_days(&mut self, days: Option<u64>) {
        if days != self.keep_days() {
            self.disk.keep_for = days.map(|days| DAY * u32::try_from(days).unwrap_or(u32::MAX));
        }
    }
}

/// Самая большая глубина, при которой кольца всех [`WRITERS`] помещаются в `bytes`. Цену записи называет сам журнал.
fn records_that_fit(bytes: u64) -> u64 {
    let memory_for = |records: usize| {
        let records = NonZeroUsize::new(records).unwrap_or(NonZeroUsize::MIN);
        Limits::memory_for(WRITERS, records) as u64
    };
    let per_record = memory_for(2) - memory_for(1);
    let overhead = memory_for(1) - per_record;
    bytes.saturating_sub(overhead) / per_record.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use recorder::{FlightRecorder, Folders, Ports};
    use std::{sync::Arc, thread};
    use trace::{Label, Recorder, Subsystem};

    static WRITER: Label = Label::thread(Subsystem::Tools, "test.memory");
    static STEP: Label = Label::new(Subsystem::Tools, Level::Telemetry, "test.memory.step");

    fn with_timings() -> BlackBoxSettings {
        let mut settings = BlackBoxSettings::default();
        settings.set_detail(Detail::Timings);
        settings
    }

    /// Минута записей трёх потоков с частотой настоящей игры на 60 кадрах, и кнопка забирает её целиком.
    #[test]
    fn a_minute_of_a_real_game_stays_in_memory_and_in_the_kept_moment() {
        let settings = with_timings();
        let recorder = settings.recorder(None);
        let journal = Recorder::new(recorder.rings()).unwrap();
        let ports = Ports {
            storages: Arc::new(Folders),
            signals: Vec::new(),
        };
        let (flight, corrections) =
            FlightRecorder::start(journal.clone(), recorder, ports).unwrap();
        assert_eq!(corrections, []);
        // Картинка, интерфейс и звук: записей в секунду.
        let rates = [1500, 1100, 400];
        let minute = settings.keep_last();
        thread::scope(|scope| {
            for rate in rates {
                let journal = journal.clone();
                scope.spawn(move || {
                    let writer = journal.writer(&WRITER).unwrap();
                    for _ in 0..rate * minute.as_secs() {
                        writer.event(&STEP).send();
                    }
                });
            }
        });
        let window = trace::Window {
            before: minute,
            after: Duration::ZERO,
        };
        let id = flight.pin(window).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let story = loop {
            if let Ok(story) = flight.fragment(id) {
                break story;
            }
            assert!(std::time::Instant::now() < deadline, "фрагмент не готов");
            thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(story.losses(), []);
        let written: u64 = rates.iter().map(|rate| rate * minute.as_secs()).sum();
        assert_eq!(story.entries().len() as u64, written);
        assert_eq!(flight.status().memory.remembers_ms, None);
    }

    #[test]
    fn events_alone_take_little_memory_and_a_small_ceiling_still_feeds_every_writer() {
        let events = BlackBoxSettings::default().recorder(None).rings();
        let timings = with_timings().recorder(None).rings();
        let ring = |limits: Limits| Limits::memory_for(1, limits.records_per_thread);
        assert!(ring(events) < 3 << 20, "{}", ring(events));
        assert!(events.records_per_thread < timings.records_per_thread);
        assert!(timings.threads() >= WRITERS);

        let mut tight = with_timings();
        tight.memory.rings_bytes = 4 * MIB;
        assert!(tight.recorder(None).rings().threads() >= WRITERS);
    }

    #[test]
    fn a_depth_written_by_the_person_is_left_alone() {
        let mut settings = with_timings();
        settings.memory.records_per_thread = 5000;
        assert_eq!(settings.recorder(None).memory.records_per_thread, 5000);
    }
}
