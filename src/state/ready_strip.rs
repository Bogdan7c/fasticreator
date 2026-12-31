//! Что из монтажа уже готово впрок: тонкая полоса над линейкой таймлайна.
use crate::model::time::TimeRange;

pub use crate::engine::ahead::frames::{Readiness, Strip};

/// Полосу составляет поток планов, а окно в каждом кадре добавляет к ней только то, что рисуют прямо сейчас.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReadyStrip {
    pub settled: Strip,
    /// Что рисуют прямо сейчас и какая доля готова.
    pub rendering: Option<(TimeRange, f32)>,
    /// Кеш полон: очередь стоит, пока ему не дадут больше места.
    pub is_stuck: bool,
}

impl ReadyStrip {
    pub fn is_empty(&self) -> bool {
        self.settled.is_empty() && self.rendering.is_none()
    }

    /// Всё, что видно, по порядку и без наложений.
    pub fn spans(&self) -> impl Iterator<Item = (TimeRange, Readiness)> + '_ {
        let current = self.rendering;
        let now = current.map(|(range, done)| (range, Readiness::Rendering(done)));
        let count = self.settled.len();
        // Сколько мест стоит впереди него: слитое место, внутри которого рисуют, делится на две части.
        let before = current.map_or(count, |(own, _)| {
            self.settled
                .partition_point(|(range, _)| range.start() < own.start())
        });
        let start = move |(range, readiness): &(TimeRange, Readiness)| {
            let end = current.map_or(range.end(), |(own, _)| range.end().min(own.start()));
            (range.start() < end).then(|| (TimeRange::assume(range.start(), end), *readiness))
        };
        let rest = move |(range, readiness): &(TimeRange, Readiness)| {
            let begin = current.map_or(range.start(), |(own, _)| range.start().max(own.end()));
            (begin < range.end()).then(|| (TimeRange::assume(begin, range.end()), *readiness))
        };
        // Последнее из них может и продолжаться за тем, что рисуют.
        let split = before.saturating_sub(1).min(count);
        let after = self.settled[split..].iter().filter_map(rest);
        let ahead = self.settled[..before].iter().filter_map(start);
        let after = after.filter(move |_| current.is_some());
        ahead.chain(now).chain(after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::time::Time;

    fn range(start: i64, end: i64) -> TimeRange {
        TimeRange::new(Time::from_ticks(start), Time::from_ticks(end)).unwrap()
    }

    /// Рисуют кусок посреди слитого места, у его края, там, где на полосе ничего нет, и не рисуют ничего: соседей это не сдвигает и не удваивает.
    #[test]
    fn what_is_being_rendered_stands_in_its_place() {
        let (ready, waiting) = (Readiness::Ready, Readiness::Waiting);
        let settled = [(range(0, 6), ready), (range(6, 15), waiting)];
        let strip = |rendering| ReadyStrip {
            settled: settled.into(),
            rendering,
            is_stuck: false,
        };
        let shown = |place: Option<TimeRange>| -> Vec<_> {
            strip(place.map(|place| (place, 0.5))).spans().collect()
        };
        let now = |place| (place, Readiness::Rendering(0.5));
        assert_eq!(shown(None), settled);
        let middle = [
            settled[0],
            (range(6, 9), waiting),
            now(range(9, 12)),
            (range(12, 15), waiting),
        ];
        assert_eq!(shown(Some(range(9, 12))), middle);
        let first = [settled[0], now(range(6, 9)), (range(9, 15), waiting)];
        assert_eq!(shown(Some(range(6, 9))), first);
        let outside = [settled[0], settled[1], now(range(18, 21))];
        assert_eq!(shown(Some(range(18, 21))), outside);
        assert!(ReadyStrip::default().is_empty());
    }
}
