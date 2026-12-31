//! Настройки записи одним типом. Хранит их вызывающий: крейт файлов настроек не читает и второй копии
//! умолчаний не держит.
//!
//! Из коробки — уровень «События» в памяти. На диск без явного включения не попадает ничего.
pub mod bounds;
mod levels;
mod limits;

pub use levels::Levels;
pub use limits::Correction;

use crate::{
    captures::CapturePoint,
    forms::{milliseconds, milliseconds_or_never},
    package::Sensitivity,
    trigger::TriggerKind,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, num::NonZeroUsize, path::PathBuf, time::Duration};
use trace::{Level, Limits, Snapshot};

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;

/// Дольше 584 миллионов лет не бывает: край берётся вместо переполнения.
pub(crate) fn milliseconds_of(length: Duration) -> u64 {
    u64::try_from(length.as_millis()).unwrap_or(u64::MAX)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub memory: Memory,
    pub disk: Disk,
    pub triggers: Triggers,
    pub captures: Captures,
    pub package: Package,
    pub pace: Pace,
}

/// Приёмник в памяти. Кольца нужны и диску: записи идут к нему через них.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Memory {
    pub enabled: bool,
    /// Что память отдаёт. Если диску нужно подробнее, в кольцах лежит больше и помнят они короче.
    pub levels: Levels,
    /// Все кольца вместе. Меняется при следующем запуске: кольца заводят один раз.
    pub rings_bytes: u64,
    /// Сколько последних записей помнит один поток. Меняется при следующем запуске.
    pub records_per_thread: u32,
    /// Все закреплённые фрагменты вместе.
    pub pinned_bytes: u64,
    /// Один фрагмент. Не поместилось — остаются записи, ближние к событию.
    pub fragment_bytes: u64,
}

/// Приёмник на диске.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Disk {
    pub enabled: bool,
    pub levels: Levels,
    /// Папка журнала. Не задана — диск не пишется, и состояние об этом говорит.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// Сколько места занимает журнал самое большее, вместе с прошлыми запусками. Отметки о сбережённом сюда не входят: каждая меньше
    /// килобайта.
    pub quota_bytes: u64,
    /// Файл такого размера заканчивают и начинают следующий.
    pub segment_bytes: u64,
    /// Файл такой длительности заканчивают и начинают следующий.
    #[serde(rename = "segment_ms", with = "milliseconds")]
    pub segment_length: Duration,
    /// Старше этого файлы удаляются.
    #[serde(rename = "keep_ms", with = "milliseconds_or_never")]
    pub keep_for: Option<Duration>,
    /// Сколько писать после включения, если запись не бессрочная.
    #[serde(rename = "stop_after_ms", with = "milliseconds_or_never")]
    pub stop_after: Option<Duration>,
    /// 0 — без сжатия, 9 — самое плотное и медленное.
    pub compression: u32,
    /// Сколько собранного ждёт диск. Не успел — новое пропускается и считается.
    pub queue_bytes: u64,
    /// Блок такого размера уходит на диск, не дожидаясь срока.
    pub block_bytes: u64,
    /// Самое долгое, что событие ждёт отправки на диск. Столько же теряется при гибели процесса.
    #[serde(rename = "flush_ms", with = "milliseconds")]
    pub flush_every: Duration,
    pub survives: Survival,
    /// Через сколько пробовать снова после отказа диска.
    #[serde(rename = "retry_ms", with = "milliseconds")]
    pub retry_after: Duration,
}

crate::forms::named_kinds! {
    /// Что переживают записанные блоки.
    pub enum Survival {
        /// Гибель программы. Блоки держит система и пишет их, когда ей удобно.
        ProcessCrash = "process_crash",
        /// Пропажу питания: каждый блок дожидается диска. Дороже для накопителя.
        PowerLoss = "power_loss",
    }
}

/// Когда закреплять фрагмент без просьбы человека.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Triggers {
    /// Сколько брать до события. Доступно лишь то, что к этому мигу ещё помнили кольца.
    #[serde(rename = "before_ms", with = "milliseconds")]
    pub before: Duration,
    #[serde(rename = "after_ms", with = "milliseconds")]
    pub after: Duration,
    /// Столько после фрагмента такая же причина нового не заводит, а только считается.
    #[serde(rename = "pause_ms", with = "milliseconds")]
    pub pause: Duration,
    /// Больше фрагментов сразу не закрепляется: каждый держит память и файлы журнала до освобождения.
    pub most_fragments: u32,
    /// Что делать, когда места под новый фрагмент нет.
    pub when_full: WhenFull,
    pub error: Occurrence,
    pub long_frame: LengthTrigger,
    pub desynchronization: LengthTrigger,
    pub memory_shortage: ShareTrigger,
    pub device_lost: Occurrence,
}

crate::forms::named_kinds! {
    /// Чем рекордер жертвует, когда фрагментов или памяти под них больше нельзя. Закреплённое человеком не
    /// уступает никогда.
    pub enum WhenFull {
        /// Старым фрагментом, который завёл сам, если новая беда не легче. Иначе мелкие подтормаживания за день
        /// заняли бы всё место, и потерю устройства закрепить было бы некуда.
        ReplaceAutomatic = "replace_automatic",
        /// Новым: заведённое раньше лежит, пока его не освободят.
        KeepAll = "keep_all",
    }
}

/// Срабатывает от самого события.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Occurrence {
    pub enabled: bool,
}

/// Срабатывает, когда длительность не меньше порога.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LengthTrigger {
    pub enabled: bool,
    #[serde(rename = "over_ms", with = "milliseconds")]
    pub over: Duration,
}

/// Срабатывает, когда занятая доля не меньше порога.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareTrigger {
    pub enabled: bool,
    pub over_percent: u32,
}

/// Глубокий захват: картинки, числа расчётов и звук рядом с записями. Держится только в памяти и уходит наружу одним
/// путём — явным экспортом пакета. Пока никто не просил, не выделяет ничего.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Captures {
    /// Держать наготове последние кадры и звук: только тогда у происшествия будет снято и то, что было до него. Стоит
    /// лишнего вычисления в каждом кадре.
    pub enabled: bool,
    /// При какой беде снимать самому. Пусто — только по просьбе.
    pub on_trouble: BTreeSet<TriggerKind>,
    pub points: BTreeSet<CapturePoint>,
    /// Сколько кадров до события и после него.
    pub before_frames: u32,
    pub after_frames: u32,
    /// Брать каждый такой по счёту кадр.
    pub every_frame: u32,
    /// Длинная сторона снимка, в точках. Больше — уменьшается.
    pub longest_side: u32,
    /// Столько байт одного расчёта физики.
    pub numbers_bytes: u64,
    /// Сколько звука до события и после него.
    #[serde(rename = "sound_before_ms", with = "milliseconds")]
    pub sound_before: Duration,
    #[serde(rename = "sound_after_ms", with = "milliseconds")]
    pub sound_after: Duration,
    /// Сколько ждать кадров после события: на паузе их может и не быть.
    #[serde(rename = "wait_ms", with = "milliseconds")]
    pub wait: Duration,
    /// Всё захваченное вместе. Столько же, не больше, занимает снятое, но ещё не прочитанное: снимки на видеокарте, у кого бы они
    /// ни ждали, и лента звука.
    pub memory_bytes: u64,
    /// Содержимое каких видов вообще разрешено захватывать.
    pub contents: BTreeSet<Sensitivity>,
}

/// Пакет инцидента.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Package {
    /// Что входит в пакет, пока человек не решил иначе. Остальное в списке состава выключено.
    pub share: BTreeSet<Sensitivity>,
    pub limit_bytes: u64,
    /// Сжатие журнала внутри пакета.
    pub compression: u32,
    /// Сколько самое большее программа ждёт один исходный файл ради пакета. Диск не ответил — пакет выходит без остальных и говорит об
    /// этом.
    #[serde(rename = "wait_for_files_ms", with = "milliseconds")]
    pub wait_for_files: Duration,
}

/// Редкие ручки: как часто крейт работает сам и сколько ждёт.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pace {
    /// Как часто забирать записи из колец. В бурном потоке рекордер сам заглядывает чаще, а потом
    /// возвращается к этому сроку.
    #[serde(rename = "collect_ms", with = "milliseconds")]
    pub collect_every: Duration,
    /// Сколько ждать поток, застигнутый посреди записи, прежде чем закончить фрагмент без него.
    #[serde(rename = "wait_for_writers_ms", with = "milliseconds")]
    pub wait_for_writers: Duration,
    /// Сколько самое большее ждать диска при остановке. Зависший диск выход не держит.
    #[serde(rename = "close_ms", with = "milliseconds")]
    pub close_within: Duration,
}

impl Memory {
    /// Столько занимает запись и в кольце, и во фрагменте.
    pub(crate) const BYTES_PER_RECORD: u64 = Snapshot::BYTES_PER_RECORD as u64;
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            enabled: true,
            levels: Levels::everywhere(Level::Events),
            rings_bytes: 24 * MIB,
            records_per_thread: 2048,
            pinned_bytes: 8 * MIB,
            fragment_bytes: 2 * MIB,
        }
    }
}

impl Default for Disk {
    fn default() -> Self {
        Self {
            enabled: false,
            levels: Levels::everywhere(Level::Events),
            folder: None,
            quota_bytes: 512 * MIB,
            segment_bytes: 16 * MIB,
            segment_length: Duration::from_secs(10 * 60),
            keep_for: Some(Duration::from_secs(14 * 24 * 3600)),
            stop_after: None,
            compression: 1,
            queue_bytes: 4 * MIB,
            block_bytes: 256 * KIB,
            flush_every: Duration::from_secs(1),
            survives: Survival::ProcessCrash,
            retry_after: Duration::from_secs(5),
        }
    }
}

impl Default for Triggers {
    fn default() -> Self {
        Self {
            before: Duration::from_secs(30),
            after: Duration::from_secs(5),
            pause: Duration::from_secs(30),
            most_fragments: 8,
            when_full: WhenFull::ReplaceAutomatic,
            error: Occurrence { enabled: true },
            long_frame: LengthTrigger {
                enabled: true,
                over: Duration::from_millis(100),
            },
            desynchronization: LengthTrigger {
                enabled: true,
                over: Duration::from_millis(80),
            },
            memory_shortage: ShareTrigger {
                enabled: true,
                over_percent: 95,
            },
            device_lost: Occurrence { enabled: true },
        }
    }
}

impl Default for Captures {
    fn default() -> Self {
        Self {
            enabled: false,
            on_trouble: BTreeSet::new(),
            points: BTreeSet::from([CapturePoint::Frame, CapturePoint::Clip]),
            before_frames: 3,
            after_frames: 3,
            every_frame: 1,
            longest_side: 640,
            numbers_bytes: MIB,
            sound_before: Duration::from_secs(2),
            sound_after: Duration::from_secs(1),
            wait: Duration::from_secs(10),
            memory_bytes: 64 * MIB,
            contents: Sensitivity::ALL.iter().copied().collect(),
        }
    }
}

impl Default for Package {
    fn default() -> Self {
        Self {
            share: BTreeSet::from([
                Sensitivity::Technical,
                Sensitivity::SystemDetails,
                Sensitivity::Settings,
                Sensitivity::Fingerprints,
            ]),
            limit_bytes: 2048 * MIB,
            compression: 6,
            wait_for_files: Duration::from_secs(10),
        }
    }
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            collect_every: Duration::from_millis(100),
            wait_for_writers: Duration::from_millis(200),
            close_within: Duration::from_secs(2),
        }
    }
}

impl Settings {
    /// Пределы журнала `trace`: по ним владелец программы заводит его при запуске. Неразумные числа уже
    /// поправлены.
    pub fn rings(&self) -> Limits {
        let memory = self.clone().checked().0.memory;
        let records = usize::try_from(memory.records_per_thread).unwrap_or(usize::MAX);
        Limits {
            memory_bytes: usize::try_from(memory.rings_bytes).unwrap_or(usize::MAX),
            records_per_thread: NonZeroUsize::new(records).unwrap_or(NonZeroUsize::MIN),
        }
    }

    /// Пишется ли что-то дороже обычной телеметрии: подробности кадров или кадры наготове.
    pub fn is_deep(&self) -> bool {
        self.ring_levels().deepest() > Level::Telemetry || self.captures.enabled
    }

    /// Сколько писать в кольца, чтобы хватило каждому включённому приёмнику.
    pub fn ring_levels(&self) -> Levels {
        let nothing = Levels::everywhere(Level::Off);
        let wanted = [
            (self.memory.enabled, &self.memory.levels),
            (self.disk.enabled, &self.disk.levels),
        ];
        let enabled = wanted.into_iter().filter(|(enabled, _)| *enabled);
        enabled.fold(nothing, |joined, (_, levels)| joined.joined(levels))
    }
}
