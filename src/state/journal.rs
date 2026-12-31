//! Что окно пишет в общий журнал о себе: сколько собирало кадр интерфейса и когда сказало человеку о неудаче или итоге. Самих слов в
//! записи нет: в них бывают имена и пути.
use trace::{JobId, Label, Level, Span, Subsystem, ThisThread};

/// Один проход интерфейса: панели, ручки и всё, что окно делает между двумя кадрами.
static FRAME: Label = Label::new(Subsystem::Interface, Level::Telemetry, "interface.frame");
/// Внизу окна появилось сообщение.
static NOTICE: Label = Label::new(Subsystem::Interface, Level::Events, "interface.notice");

/// Отрезок кончается вместе с проходом.
pub fn composing() -> Span<ThisThread> {
    trace::event(&FRAME).about(JobId::fresh()).start()
}

pub fn noticed() {
    trace::event(&NOTICE).send();
}
