//! Граф звука: из чего он состоит, как считается и чему обязан быть равен его ответ.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `time`, `tempo` | Отсчёты, время проекта, кадры видео и доли такта: один точный пересчёт |
//! | `block` | Адрес куска звука: место, длина, частота, раскладка, поколение |
//! | `node`, `library` | Описание узла из папки; встроенные узлы |
//! | `graph`, `timing` | Проверка графа, порядок, задержки ветвей, хвост и прогрев |
//! | `score`, `orders` | Автоматика, ноты и удары в моментах проекта и в отсчётах блока |
//! | `shader` | Готовый текст WGSL для каждого прохода и таблица чисел к нему |
//! | `reference` | Процессорный эталон |
//!
//! Крейт не знает видеокарты, FFmpeg и окна. Исполняет граф `media-engine`: отдаёт шейдеры видеокарте, а эталону —
//! то, что она не успела.
//!
//! **Главное обещание.** Ответ графа зависит только от номера отсчёта проекта, партитуры и входа. Как звук нарезан
//! на блоки, слиты ли проходы и с какого места начали — на него не влияет.
#![forbid(unsafe_code)]

mod block;
mod graph;
mod library;
mod node;
mod orders;
mod reference;
mod score;
mod settling;
pub mod shader;
mod tempo;
mod time;
mod timing;
mod wave;

pub use block::{Arrangement, Block, Direction, Generation, Layout, Onset};
pub use graph::{
    CheckedGraph, Graph, GraphError, Link, NodeKey, Origin, Passage, Passes, Source, Step, Wire,
};
pub use library::{built_in, built_in_node};
pub use node::{
    Extent, FORMAT_VERSION, FolderError, HitPort, InputPort, Lasting, Length, Memory, MemoryShape,
    Node, NodeError, NodeFiles, NodeKind, NotePort, OnSilence, Over, Peaks, Place, Problem,
    ReachFrom, RingLength, signal,
};
pub use orders::{Cursor, Orders, TimedStep};
/// Имя узла, входа или ручки.
pub use property::{Id, Knob, KnobValue};
pub use reference::{Machine, NoReference, input_cursor, linked_inputs};
pub use score::{
    Automation, Course, Event, EventKind, Hit, Note, NoteId, Notes, Pitch, PitchCourse,
    PlayedScore, Point, Ramp, Score, ScoreError, Segment, SoundingNote, Strike, Strikes,
};
pub use tempo::{Anchor, BEAT_PLACES, BarPlace, Beat, Meter, Tempo, TempoError, TempoMap};
pub use time::{ProjectTime, SampleRate, TICKS_PER_SECOND, VideoRate};
pub use timing::{GraphPeaks, StepTiming, Timing, TimingError, TimingRequest, memory_length};
