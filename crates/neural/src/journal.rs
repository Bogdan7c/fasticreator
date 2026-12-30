//! Что нейросети пишут в общий журнал: одна запись на задание. Сколько оно ждало очереди и сколько считалось, видно по ней одной,
//! а имени модели и картинок в ней нет.
use crate::engine::Urgency;
use std::time::Instant;
use trace::{JobId, Label, Level, Subsystem, Value};

/// Задание ушло из очереди: посчитано, брошено или не удалось.
pub static JOB: Label = Label::new(Subsystem::Networks, Level::Telemetry, "networks.job")
    .with_values(&["urgency", "waited", "pieces", "result"]);
pub static FAILED: Label =
    Label::new(Subsystem::Networks, Level::Events, "networks.failed").with_values(&["urgency"]);

/// Чем задание кончилось. Числа не переставляют: по ним читают и старые записи.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    Done = 1,
    Failed = 2,
    /// Ответа перестали ждать или очередь закрылась раньше.
    Abandoned = 3,
}

/// Жизнь одного задания: от очереди до ответа.
pub(crate) struct Story {
    urgency: Urgency,
    asked: Instant,
    /// Когда взялись за первый кусок.
    begun: Option<Instant>,
    pieces: u64,
    is_told: bool,
}

impl Story {
    pub fn new(urgency: Urgency) -> Self {
        Self {
            urgency,
            asked: Instant::now(),
            begun: None,
            pieces: 0,
            is_told: false,
        }
    }

    pub fn takes_a_piece(&mut self) {
        self.begun.get_or_insert_with(Instant::now);
        self.pieces += 1;
    }

    pub fn ends(&mut self, ended: Ended) {
        if std::mem::replace(&mut self.is_told, true) {
            return;
        }
        let waited = self.begun.map_or_else(
            || self.asked.elapsed(),
            |begun| begun.saturating_duration_since(self.asked),
        );
        let urgency = Value::code(self.urgency as i64 + 1);
        trace::event(&JOB)
            .about(JobId::fresh())
            .value(urgency)
            .value(Value::duration(waited))
            .value(Value::count(self.pieces))
            .value(Value::code(ended as i64))
            .span(self.begun.unwrap_or(self.asked), Instant::now());
        if ended == Ended::Failed {
            trace::event(&FAILED).value(urgency).send();
        }
    }
}

impl Drop for Story {
    /// Ушло без ответа: его бросили.
    fn drop(&mut self) {
        self.ends(Ended::Abandoned);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Меряют ожидание до первого куска, а не до ответа: иначе долгий счёт выглядел бы очередью.
    #[test]
    fn waiting_ends_with_the_first_piece() {
        let mut story = Story::new(Urgency::Interactive);
        let asked = story.asked;
        story.asked = asked - Duration::from_secs(5);
        story.takes_a_piece();
        let begun = story.begun;
        story.takes_a_piece();
        assert_eq!((story.begun, story.pieces), (begun, 2));
        story.ends(Ended::Done);
        assert!(story.is_told);
    }
}
