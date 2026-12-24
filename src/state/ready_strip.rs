//! Что из монтажа уже готово впрок: тонкая полоса над линейкой таймлайна.
use crate::model::time::TimeRange;

/// Как обстоят дела у места монтажа. Место, которое и так играет плавно, сюда не попадает.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Readiness {
    /// Идёт с диска.
    Ready,
    /// Готовится прямо сейчас; доля от 0 до 1.
    Rendering(f32),
    /// Дойдёт очередь.
    Waiting,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReadyStrip {
    /// По порядку, без наложений.
    pub spans: Vec<(TimeRange, Readiness)>,
    /// Кеш полон: очередь стоит, пока ему не дадут больше места.
    pub is_stuck: bool,
}

impl ReadyStrip {
    /// Соседние места в одном состоянии сливаются: полоса не рябит стыками.
    pub fn add(&mut self, range: TimeRange, readiness: Readiness) {
        if let Some((last, known)) = self.spans.last_mut()
            && *known == readiness
            && last.end() == range.start()
        {
            *last = TimeRange::assume(last.start(), range.end());
            return;
        }
        self.spans.push((range, readiness));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::time::Time;

    fn range(start: i64, end: i64) -> TimeRange {
        TimeRange::new(Time::from_ticks(start), Time::from_ticks(end)).unwrap()
    }

    #[test]
    fn neighbours_in_the_same_state_become_one_span() {
        let mut strip = ReadyStrip::default();
        strip.add(range(0, 3), Readiness::Ready);
        strip.add(range(3, 6), Readiness::Ready);
        strip.add(range(6, 9), Readiness::Waiting);
        strip.add(range(12, 15), Readiness::Waiting);
        let expected = [
            (range(0, 6), Readiness::Ready),
            (range(6, 9), Readiness::Waiting),
            (range(12, 15), Readiness::Waiting),
        ];
        assert_eq!(strip.spans, expected);
    }
}
