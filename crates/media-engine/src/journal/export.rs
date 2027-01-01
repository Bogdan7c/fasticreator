//! Экспорт: когда начат и чем кончился, а подробнее — чем занят каждый кадр файла.
use super::error_code;
use crate::{
    error::{EngineError, Result},
    export::ExportErrand,
};
use trace::{FrameTrace, JobId, Label, Level, Span, Subsystem, ThisThread, Value};

pub static EXPORT_STARTED: Label =
    Label::new(Subsystem::Export, Level::Events, "export.started").with_values(&["frames"]);
pub static EXPORT_FINISHED: Label =
    Label::new(Subsystem::Export, Level::Events, "export.finished").with_values(&["frames"]);
/// Остановил человек: это не сбой.
pub static EXPORT_CANCELLED: Label =
    Label::new(Subsystem::Export, Level::Events, "export.cancelled").with_values(&["frames"]);
pub static EXPORT_FAILED: Label =
    Label::new(Subsystem::Export, Level::Events, "export.failed").with_values(&["frames", "code"]);
/// Один кадр файла: собран, закодирован и сведён его звук.
pub static EXPORT_FRAME: Label =
    Label::new(Subsystem::Export, Level::Telemetry, "export.frame").with_values(&["index"]);
pub static ENCODE: Label = Label::new(Subsystem::Export, Level::Telemetry, "export.encode");
pub static EXPORT_SOUND: Label = Label::new(Subsystem::Export, Level::Telemetry, "export.sound");

/// История одного экспорта.
pub(crate) struct ExportStory {
    job: JobId,
    /// Сколько кадров уже в файле.
    written: u64,
}

impl ExportStory {
    /// `frames` — сколько кадров будет в файле.
    pub(crate) fn begin(errand: &ExportErrand, frames: i64) -> Self {
        let job = errand.job.unwrap_or_else(JobId::fresh);
        trace::event(&EXPORT_STARTED)
            .about(job)
            .caused_by_all(&errand.causes)
            .value(Value::count(u64::try_from(frames).unwrap_or_default()))
            .send();
        Self { job, written: 0 }
    }

    /// Экспорт не дошёл и до первого кадра.
    pub(crate) fn never_began(errand: &ExportErrand, error: &EngineError) {
        let story = Self::begin(errand, 0 /* frames */);
        story.tell_failure(error);
    }

    /// Начинает кадр файла. Части его работы пишут под номерами из ответа.
    pub(crate) fn frame(&self) -> (Span<ThisThread>, FrameTrace) {
        let frame = FrameTrace::ordered(None);
        let span = trace::event(&EXPORT_FRAME)
            .about(frame.frame)
            .about(self.job)
            .caused_by(frame.work)
            .value(Value::count(self.written))
            .start();
        (span, frame)
    }

    pub(crate) const fn frame_is_written(&mut self) {
        self.written += 1;
    }

    pub(crate) fn end(self, outcome: &Result<()>) {
        let label = match outcome {
            Ok(()) => &EXPORT_FINISHED,
            Err(EngineError::Cancelled) => &EXPORT_CANCELLED,
            Err(error) => return self.tell_failure(error),
        };
        let mut record = trace::event(label);
        record
            .about(self.job)
            .value(Value::count(self.written))
            .send();
    }

    fn tell_failure(&self, error: &EngineError) {
        let mut record = trace::event(&EXPORT_FAILED);
        let record = record.about(self.job).value(Value::count(self.written));
        record.value(error_code(error)).send();
    }
}
