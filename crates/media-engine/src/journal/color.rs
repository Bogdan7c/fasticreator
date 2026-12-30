//! Цвет глазами журнала: таблицы, которые пришлось везти в видеопамять.
use trace::{FrameTrace, Label, Level, Span, Subsystem, ThisThread, Value};

/// Таблица цвета едет в видеопамять: первый её кадр этого ждёт.
pub static COLOR_TABLE: Label =
    Label::new(Subsystem::Color, Level::Telemetry, "color.table").with_values(&["points"]);

/// `points` — сколько цветов в таблице.
pub(crate) fn uploading_table(points: usize, frame: FrameTrace) -> Span<ThisThread> {
    trace::event(&COLOR_TABLE)
        .about(trace::JobId::fresh())
        .caused_by(frame.work)
        .value(Value::count(points as u64))
        .start()
}
