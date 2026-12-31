//! Чёрный ящик программы: хранит последние записи [`trace`] в памяти и, если разрешили, на диске,
//! закрепляет фрагмент вокруг беды и собирает по нему пакет инцидента.
//!
//! ```
//! use recorder::{FlightRecorder, Folders, Ports, Reading, Settings, Signal, TriggerKind};
//! use std::{sync::Arc, time::Duration};
//! use trace::{Label, Level, Recorder, Subsystem};
//!
//! static FAILED: Label = Label::new(Subsystem::Files, Level::Events, "files.failed");
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let settings = Settings::default(); // Их хранит программа: крейт файлов настроек не читает.
//! let journal = Recorder::new(settings.rings())?;
//! trace::install(journal.clone())?;
//! let ports = Ports {
//!     storages: Arc::new(Folders),
//!     signals: vec![Signal {
//!         kind: TriggerKind::Error,
//!         label: &FAILED,
//!         reading: Reading::Occurrence,
//!     }],
//! };
//! let (flight, corrections) = FlightRecorder::start(journal, settings, ports)?;
//! assert!(corrections.is_empty());
//!
//! trace::event(&FAILED).send();
//! flight.collect_now();
//! assert_eq!(flight.status().fragments.len(), 1, "ошибка закрепила фрагмент сама");
//! let story = flight.remembered(Duration::from_secs(60))?;
//! assert_eq!(story.entries()[0].name(), "files.failed");
//! # Ok(())
//! # }
//! ```
//!
//! **Пять уровней.** События, состояние и исполнение — уровни [`trace::Level`], свои у каждой подсистемы и
//! у каждого приёмника ([`Levels`]). Захват — [`FlightRecorder::keep_captured`]: куски приносит владелец программы,
//! живут они вместе со своим фрагментом, а пока их нет, не выделено ничего. Пакет — [`Draft`]: на диск попадает только
//! по явной просьбе.
//!
//! **Приёмники независимы.** Память, диск или оба ([`Settings`]). Пока диск выключен, крейт к хранилищу не
//! обращается вовсе: ни файла, ни папки. После гибели процесса память пропадает, а на диске читаются все
//! законченные блоки ([`Journal`]). Записи идут к диску через те же кольца, поэтому подробности ради диска
//! укорачивают память: сколько она помнит, говорит [`MemoryStatus::remembers_ms`].
//!
//! **У папки журнала один пишущий.** Второй — другая программа или другой рекордер — ждёт, пока папка
//! освободится, и говорит об этом ([`DiskState::FolderBusy`]). Кому нужны два журнала сразу, называет две папки.
//!
//! **Место под фрагменты.** Закреплённое человеком лежит до освобождения. Заведённое самим рекордером может
//! уступить место новой беде, если та не легче, и просьбе человека: [`WhenFull`], [`FlightRecorder::keep`]. На диске рядом с
//! журналом лежит отметка о каждом закреплённом человеком: она переживает и смену настроек, и перезапуск программы
//! ([`DiskStatus::kept_before`]).
//!
//! **Чужого не стирают.** Своё рекордер узнаёт по подписи внутри файла, а не по имени; ссылок и каналов не открывает.
//!
//! **Никто не ждёт.** Пишущие потоки о рекордере не знают. Собирающий поток складывает готовое в
//! ограниченную очередь, и только пишущий поток ждёт диск. Медленный или полный диск — это пропуски,
//! посчитанные в [`Status`] и названные в самом журнале, а не остановка.
//!
//! **Сам о себе рекордер в журнал не пишет.** Его состояние — [`Status`]. Записи, которые в его потоках
//! сделало чужое хранилище, видны, но не заводят ни фрагмента, ни новой записи на диск.
//!
//! **Честность.** Рассказ ([`Story`]) и ответ ([`Answer`]) называют потери, погрешность часов и то, чего
//! записи не знают. «Этого не было» верно, только если [`Answer::is_complete`], и только до подробности
//! [`Query::depth`]: чего не записывали, того молчание не опровергает.
#![forbid(unsafe_code)]

mod block;
mod captures;
mod chain;
mod chapter;
mod collector;
mod coverage;
mod disk;
mod entry;
mod explain;
mod flight;
mod forms;
mod fragments;
mod history;
mod journal;
mod package;
mod query;
mod settings;
mod status;
mod storage;
mod story;
mod trigger;
mod wire;

pub use block::{FORMAT_VERSION, Fault};
pub use captures::{
    CaptureColor, CaptureLayout, CaptureNote, CapturePixel, CapturePoint, CaptureRefused, Captured,
    DrawnFor, Reduction,
};
pub use chain::{Arrival, Chain, ChainLink, Kin, Lived};
pub use disk::{DiskState, DiskStatus, KeptBefore};
pub use entry::{
    Clock, Entry, IdText, Kind, Link, Loss, LossReason, LostBy, LostRecords, Period, ProcessorTime,
};
pub use explain::{Delay, Explanation, Leading, SubsystemName};
pub use flight::{Applied, DraftError, FlightRecorder, MemoryIsOff, Ports, Settled};
pub use fragments::{
    FragmentId, FragmentInfo, FragmentMemory, FragmentNotReady, FragmentState, PinRefused,
};
pub use journal::{Ending, FaultPlace, FileCheck, Journal, Session};
pub use package::{
    Cancel, Choice, Conclusion, Draft, Evidence, ExportError, Exported, Fact, Hidden, Item, ItemId,
    Limit, Missing, Offer, OpenError, Package, PackageCheck, PackedFile, PackedFileCheck,
    PieceKind, Problem, Sensitivity, Size, Total, WhyMissing,
};
pub use query::{Answer, Page, Place, Query, Row, Scope};
pub use settings::{
    Captures, Correction, Disk, LengthTrigger, Levels, Memory, Occurrence, Pace,
    Package as PackageSettings, Settings, ShareTrigger, Survival, Triggers, WhenFull, bounds,
};
pub use status::{Cost, MemoryStatus, Metric, Status, Unavailable, WhyUnavailable};
pub use storage::{Claim, Folders, Links, Sink, Storage, Storages, StoredFile, open_regular};
pub use story::Story;
pub use trigger::{Fired, Pinned, Reading, Signal, TriggerKind, WhoCaptures};
