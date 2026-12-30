//! Что порты движка пишут в общий журнал.
use media_engine::time::MediaTime;
use trace::{FrameTrace, Label, Level, Span, Subsystem, ThisThread, Value};

/// Кадр для чужой программы: от начала сборки до отправки видеокарте. Окна он не касается, и показа у него нет.
pub static CLIENT_FRAME: Label =
    Label::new(Subsystem::Clients, Level::Telemetry, "clients.frame").with_values(&["at"]);

pub(super) fn drawing(frame: FrameTrace, at: MediaTime) -> Span<ThisThread> {
    trace::event(&CLIENT_FRAME)
        .about(frame.frame)
        .about(frame.work)
        .caused_by(frame.work)
        .value(Value::ticks(at.ticks()))
        .start()
}
