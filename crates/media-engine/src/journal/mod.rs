//! Что движок пишет в общий журнал: путь кадра от плана до окна, файлы, звук, часы и экспорт.
//!
//! Номера кадра едут вместе с его работой ([`trace::FrameTrace`]), поэтому каждая запись знает, о каком она кадре, а
//! отрезок внутри отрезка — внутри какой он работы. По записям одного кадра видно, что держало его дольше всего.
//! Имён файлов, клипов и эффектов здесь нет: только номера и коды.
//!
//! Метки открыты: владелец чёрного ящика по ним решает, что считать бедой. Смысл, уровни и единицы каждой
//! перечислены в `docs/core/events.md`.
mod cache;
mod color;
mod export;
mod files;
mod frames;
mod part;
mod sound;

pub(crate) use cache::{Cache, Lookups};
pub(crate) use color::uploading_table;
pub(crate) use export::ExportStory;
pub(crate) use files::{Opening, on_processor};
pub(crate) use frames::{
    FrameWatch, Skip, Stumble, WhySkipped, WhyStood, drifted, failed, handed, laying, ordered,
    planned, preparing, skipped, stumbled, unused, window_away,
};
pub(crate) use part::Part;
pub(crate) use sound::{
    BlockStory, CurrentWork, SoundWatch, WhyLost, card_lost, card_opened, card_returned,
    sound_handed,
};

pub use cache::LOOKED;
pub use color::COLOR_TABLE;
pub use export::{
    ENCODE, EXPORT_CANCELLED, EXPORT_FAILED, EXPORT_FINISHED, EXPORT_FRAME, EXPORT_SOUND,
    EXPORT_STARTED,
};
pub use files::{IMPORT, ON_PROCESSOR, OPEN, OPEN_AHEAD, READ, WAIT_OPEN};
pub use frames::{
    CLOCK_AHEAD, DRIFT, FAILED, HANDED, LATE, LAY, ORDERED, PICTURE_AWAY, PLAN, PREPARE, READY,
    READY_FRAMES, SKIPPED, STUMBLED, UNUSED, WINDOW_AWAY,
};
pub use sound::{
    BLOCK, CARD_LOST, CARD_OPENED, CARD_REROUTED, CARD_RETURNED, CLOCK_JUMPED, REALTIME_DENIED,
    SOUND_AWAY, SOUND_CLIP, SOUND_HANDED, SOUND_LATE, STARVED, XRUN,
};

use crate::error::EngineError;
use frames::signed;
use std::time::Instant;
use trace::{JobId, Label, Subsystem, Value};

/// Роли потоков движка: под этими именами их записи видны в журнале.
pub(crate) static PICTURE_THREAD: Label =
    Label::thread(Subsystem::Playback, "playback.picture_thread");
pub(crate) static SOUND_THREAD: Label = Label::thread(Subsystem::Sound, "sound.thread");
pub(crate) static OPENING_THREAD: Label =
    Label::thread(Subsystem::Decoding, "decoding.opening_thread");

/// Заносит метки движка и видеокарты в общий список заранее.
pub fn declare() {
    gpu::journal::declare();
    trace::declare(&[
        &PLAN,
        &ORDERED,
        &PREPARE,
        &LAY,
        &READY,
        &LATE,
        &SKIPPED,
        &STUMBLED,
        &FAILED,
        &HANDED,
        &UNUSED,
        &READY_FRAMES,
        &WINDOW_AWAY,
        &PICTURE_AWAY,
        &DRIFT,
        &CLOCK_AHEAD,
        &OPEN,
        &OPEN_AHEAD,
        &WAIT_OPEN,
        &READ,
        &IMPORT,
        &ON_PROCESSOR,
        &LOOKED,
        &BLOCK,
        &SOUND_CLIP,
        &SOUND_LATE,
        &SOUND_AWAY,
        &SOUND_HANDED,
        &STARVED,
        &XRUN,
        &CARD_OPENED,
        &CARD_LOST,
        &CARD_RETURNED,
        &CARD_REROUTED,
        &REALTIME_DENIED,
        &CLOCK_JUMPED,
        &EXPORT_STARTED,
        &EXPORT_FINISHED,
        &EXPORT_CANCELLED,
        &EXPORT_FAILED,
        &EXPORT_FRAME,
        &ENCODE,
        &EXPORT_SOUND,
    ]);
}

/// Отрезок, о котором узнали, когда он уже кончился: кого-то не было на месте. Отвечает номером, и на него ссылаются те,
/// кому это помешало. `None` — длительностей не пишут. `after` — работа, за которой его видели последней, если о ней
/// известно.
fn absence(
    label: &'static Label,
    from: Instant,
    until: Instant,
    after: Option<JobId>,
) -> Option<JobId> {
    trace::is_recorded(label).then(|| {
        let absence = JobId::fresh();
        trace::event(label)
            .about(absence)
            .caused_by(after)
            .span(from, until);
        absence
    })
}

fn number(count: usize) -> Value {
    Value::count(u64::try_from(count).unwrap_or(u64::MAX))
}

/// Вид отказа числом. Слова отказа в журнал не идут: в них бывает путь к файлу. Числа не переставляют, по ним читают
/// и старые записи.
fn error_code(error: &EngineError) -> Value {
    /// С этого числа идут отказы видеокарты: их вид добавляется сверху.
    const CARD: i64 = 100;
    Value::code(match error {
        EngineError::SourceMissing(_) => 1,
        EngineError::Open { .. } => 2,
        EngineError::NoStream { .. } => 3,
        EngineError::Decode { .. } => 4,
        EngineError::Filter { .. } => 5,
        EngineError::Encode(_) => 6,
        EngineError::Output { .. } => 7,
        EngineError::AudioDevice(_) => 8,
        EngineError::Microphone(_) => 9,
        EngineError::InvalidRequest(_) => 10,
        // Числа с 17 по 19 заняты отказами вырезанных масок.
        EngineError::PhysicsBroke => 20,
        EngineError::NothingToTrack => 11,
        EngineError::SurfaceChanges => 12,
        EngineError::Cancelled => 13,
        EngineError::PlaceTaken(_) => 15,
        EngineError::FolderChanged(_) => 16,
        EngineError::FilmBusy(_) => 17,
        EngineError::FilmDamaged(_) => 18,
        EngineError::NotCutOut { .. } => 19,
        // Числом 20 его называли, пока оно не оказалось занято физикой.
        EngineError::SourceChanged(_) => 23,
        EngineError::NotCovered { .. } => 21,
        EngineError::NotSteadied { .. } => 22,
        EngineError::VideoBlockSpent => 24,
        EngineError::MicrophoneLate => 25,
        EngineError::MicrophoneSilent => 26,
        EngineError::Neural(_) | EngineError::Gpu(_) | EngineError::Shader { .. } => {
            // Сеть отказывает и сама по себе: тогда вида отказа у видеокарты нет.
            error
                .gpu_fault()
                .map_or(14, |fault| CARD + gpu::journal::fault_number(fault))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpu::GpuFault;
    use std::path::PathBuf;
    use trace::Number;

    /// Отказ видеокарты узнаётся, чьей бы работой она ни была занята, а путь к файлу в записи не попадает: в ней
    /// для него нет места.
    #[test]
    fn a_failure_becomes_a_number_and_the_card_keeps_its_own() {
        let code = |error: &EngineError| match error_code(error).number {
            Number::Whole(code) => code,
            Number::Real(_) => i64::MIN,
        };
        let lost = EngineError::gpu(GpuFault::Lost, "пропала");
        assert_eq!(
            code(&lost),
            100 + gpu::journal::fault_number(GpuFault::Lost)
        );
        let missing = EngineError::SourceMissing(PathBuf::from("/личное/видео.mp4"));
        assert_eq!(code(&missing), 1);
        assert_eq!(code(&EngineError::Neural("нет весов".into())), 14);
        assert_ne!(code(&EngineError::Cancelled), code(&missing));
    }
}
