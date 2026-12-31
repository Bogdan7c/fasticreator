//! Что порты движка пишут в общий журнал.
use media_engine::time::MediaTime;
use trace::{FrameTrace, Label, Level, RevisionId, Span, Subsystem, ThisThread, Value};

/// Кадр для чужой программы: от начала сборки до отправки видеокарте. Окна он не касается, и показа у него нет.
pub static CLIENT_FRAME: Label =
    Label::new(Subsystem::Clients, Level::Telemetry, "clients.frame").with_values(&["at"]);

pub(super) fn drawing(
    frame: FrameTrace,
    at: MediaTime,
    revision: protocol::Revision,
) -> Span<ThisThread> {
    trace::event(&CLIENT_FRAME)
        .about(frame.frame)
        .about(frame.work)
        .caused_by(RevisionId::new(revision.0))
        .value(Value::ticks(at.ticks()))
        .start()
}
