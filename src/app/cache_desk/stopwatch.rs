//! Время одной работы помощника без пауз, на которые его просили подождать.
use std::time::{Duration, Instant};

/// Сколько работы должно пройти, чтобы судить о скорости. На меньшем всё решает один кадр.
const TELLING: f32 = 0.05;

/// Из чего складывается время работы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Timing {
    /// Запуск помощника и видеокарты. От величины работы он не зависит.
    pub(super) start: Duration,
    /// Сама работа целиком.
    pub(super) work: Duration,
}

pub(super) struct Stopwatch {
    counted: Duration,
    /// С какого момента идёт отсчёт. `None` — работа стоит.
    ticking: Option<Instant>,
    /// Первая и последняя вести о готовой доле.
    news: Option<[(Duration, f32); 2]>,
}

impl Stopwatch {
    pub(super) const fn started(now: Instant) -> Self {
        Self {
            counted: Duration::ZERO,
            ticking: Some(now),
            news: None,
        }
    }

    pub(super) fn hold(&mut self, is_held: bool, now: Instant) {
        if is_held {
            self.counted = self.worked(now);
        }
        self.ticking = match (is_held, self.ticking) {
            (true, _) => None,
            (false, ticking) => Some(ticking.unwrap_or(now)),
        };
    }

    pub(super) fn note(&mut self, progress: f32, now: Instant) {
        let seen = (self.worked(now), progress);
        let first = self.news.map_or(seen, |[first, _]| first);
        self.news = Some([first, seen]);
    }

    /// `None` — судить пока не по чему.
    pub(super) fn timing(&self) -> Option<Timing> {
        let [(first_at, first), (last_at, last)] = self.news?;
        if last - first < TELLING {
            return None;
        }
        let work = last_at.saturating_sub(first_at).as_secs_f64() / f64::from(last - first);
        let work = Duration::from_secs_f64(work);
        Some(Timing {
            start: first_at.saturating_sub(work.mul_f32(first)),
            work,
        })
    }

    fn worked(&self, now: Instant) -> Duration {
        let ticking = self
            .ticking
            .map(|since| now.saturating_duration_since(since));
        self.counted + ticking.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_and_the_start_are_not_counted_as_work() {
        let begun = Instant::now();
        let at = |seconds| begun + Duration::from_secs(seconds);
        let mut watch = Stopwatch::started(begun);
        assert_eq!(watch.timing(), None);
        // Три секунды запуска, потом по секунде на десятую долю.
        watch.note(0.125, at(4));
        assert_eq!(watch.timing(), None, "одна весть ничего не говорит");
        watch.hold(true, at(5));
        watch.hold(true, at(50));
        watch.hold(false, at(105));
        watch.note(0.375, at(106));
        let timing = watch.timing().unwrap();
        assert_eq!(timing.work, Duration::from_secs(8));
        assert_eq!(timing.start, Duration::from_secs(3));
    }
}
