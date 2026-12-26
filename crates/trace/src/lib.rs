//! Запись событий для всех слоёв: что произошло, когда, из-за чего и сколько это стоило.
//!
//! Владелец программы заводит [`Recorder`], называет предел памяти и уровни подсистем и делает журнал общим:
//!
//! ```
//! use std::{num::NonZeroUsize, time::Duration};
//! use trace::{FrameId, JobId, Label, Level, Limits, Recorder, Subsystem, Value};
//!
//! static DECODE: Label = Label::new(Subsystem::Decoding, Level::Telemetry, "decoding.decode")
//!     .with_values(&["read"]);
//! static LATE: Label = Label::new(Subsystem::Playback, Level::Events, "playback.frame_late")
//!     .with_values(&["late_by"]);
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let records_per_thread = NonZeroUsize::new(1024).ok_or("пустое кольцо")?;
//! let recorder = Recorder::new(Limits {
//!     memory_bytes: Limits::memory_for(8, records_per_thread),
//!     records_per_thread,
//! })?;
//! recorder.set_every_level(Level::Telemetry);
//! trace::install(recorder)?;
//!
//! // В любом слое: отрезок закончится сам, событие уйдёт сразу.
//! let mut decode = trace::event(&DECODE).about(JobId::new(7)).start();
//! decode.value(Value::bytes(4096));
//! let decoded = decode.id();
//! decode.end();
//! trace::event(&LATE)
//!     .about(FrameId::new(5))
//!     .caused_by(decoded)
//!     .value(Value::duration(Duration::from_millis(12)))
//!     .send();
//!
//! // Читающий поток: последние секунды и причины кадра.
//! let recorder = trace::installed().ok_or("журнала нет")?;
//! let snapshot = recorder.last(Duration::from_secs(5));
//! assert!(snapshot.causes().origins(FrameId::new(5)).contains(&JobId::new(7).into()));
//! # Ok(())
//! # }
//! ```
//!
//! **Цена.** При выключенной подсистеме событие — одно чтение атомика. При включённой запись собирается на
//! стеке и ложится в кольцо своего потока без замков, строк и выделений. Память берётся один раз, когда
//! потоку впервые достаётся нетронутое кольцо; кому нельзя и этого, занимает [`Writer`] заранее.
//!
//! **Память.** Колец столько, сколько вмещает предел из [`Limits`]. Кольцо закончившегося потока переходит
//! следующему вместе с записями. Не хватило кольца — записи потока считаются в [`Status::unplaced`].
//!
//! **Честность.** Вытесненное считается по каждому пишущему, время устройства переводится только по сверкам
//! и с погрешностью, а чего журнал не знает, то он так и называет.
#![forbid(unsafe_code)]

mod clock;
mod codes;
mod global;
mod graph;
mod ids;
mod label;
mod lane;
mod levels;
mod reader;
mod record;
mod recorder;
mod ring;
mod snapshot;
mod value;
mod writer;

pub use clock::{
    ClockBook, ClockHistory, ClockId, ClockJumped, ClockSample, DeviceClock, DeviceClockId,
    DeviceClockSpec, Estimate, Moment, Stamp, When,
};
pub use global::{
    AlreadyInstalled, ThisThread, event, install, installed, is_recorded, name_thread,
};
pub use graph::CauseGraph;
pub use ids::{
    EventId, FrameId, Id, JobId, OperationId, PlanId, Reference, RevisionId, SubmissionId,
    ThreadNumber,
};
pub use label::{Label, declare, known_labels};
pub use levels::{Level, Subsystem};
pub use reader::{Batch, Loss, Lost, Reader, Start, Whose};
pub use record::{Phase, Record};
pub use recorder::{Limits, MemoryTooSmall, NoFreeRing, Recorder, Status, TooManyClocks};
pub use snapshot::{Capture, Interval, Snapshot, Window};
pub use value::{Number, Unit, Value};
pub use writer::{Destination, Event, Span, Writer};
