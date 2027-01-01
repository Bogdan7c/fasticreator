//! Когда смотреть на диск: сразу после новости — часто, пока файл не перестанут писать, а без новостей — редко.
use std::time::{Duration, Instant};

/// Как часто смотреть на диск.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookPace {
    /// Пока на диске что-то меняется.
    pub settling: Duration,
    /// Пока новостей нет: на случай, если рассказать о них некому.
    pub quiet: Duration,
}

/// Файлы пишут не мигом, поэтому перемене верят, когда увидели её второй раз такой же. Столько взглядов и нужно после последней новости.
const LOOKS_TO_BELIEVE: u8 = 2;

#[derive(Debug)]
pub struct Looks {
    pace: LookPace,
    /// Когда смотрели в последний раз. `None` — ещё не смотрели.
    last: Option<Instant>,
    /// Сколько частых взглядов ещё впереди.
    left: u8,
}

impl Looks {
    /// Первый взгляд — сразу: что лежало на диске, пока за ним не следили, неизвестно.
    pub const fn new(pace: LookPace) -> Self {
        Self {
            pace,
            last: None,
            left: LOOKS_TO_BELIEVE,
        }
    }

    /// Сроки сменились. Когда смотрели и ждут ли ещё перемен, от этого не меняется.
    pub const fn set_pace(&mut self, pace: LookPace) {
        self.pace = pace;
    }

    /// На диске что-то случилось.
    pub const fn hear_news(&mut self) {
        self.left = LOOKS_TO_BELIEVE;
    }

    /// Посмотрели.
    pub const fn looked(&mut self, now: Instant) {
        self.last = Some(now);
        self.left = self.left.saturating_sub(1);
    }

    /// Когда смотреть снова. `now` — ответ для того, кто ещё не смотрел.
    pub fn next(&self, now: Instant) -> Instant {
        let Some(last) = self.last else {
            return now;
        };
        let wait = if self.left > 0 {
            self.pace.settling
        } else {
            self.pace.quiet
        };
        last + wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACE: LookPace = LookPace {
        settling: Duration::from_millis(500),
        quiet: Duration::from_secs(10),
    };

    #[test]
    fn two_quick_looks_after_the_last_news_and_then_rare_ones() {
        let start = Instant::now();
        let mut looks = Looks::new(PACE);
        assert_eq!(looks.next(start), start, "первый — сразу");
        looks.looked(start);
        assert_eq!(looks.next(start), start + PACE.settling);
        let second = start + PACE.settling;
        looks.looked(second);
        assert_eq!(looks.next(second), second + PACE.quiet);
        // Новость посреди покоя: ждать нечего, срок частого взгляда уже прошёл.
        let news = second + Duration::from_secs(3);
        looks.hear_news();
        assert!(looks.next(news) < news);
        looks.looked(news);
        assert_eq!(looks.next(news), news + PACE.settling);
        // Файл пишут долго: каждая новость отодвигает покой, но чаще смотреть не заставляет.
        for step in 1..10 {
            looks.hear_news();
            looks.hear_news();
            let now = news + PACE.settling * step;
            assert_eq!(looks.next(now), now);
            looks.looked(now);
        }
        let last = news + PACE.settling * 10;
        looks.looked(last);
        assert_eq!(looks.next(last), last + PACE.quiet);
    }
}
