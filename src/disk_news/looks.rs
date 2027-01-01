//! Когда смотреть на диск: после новости и после перемены, которую застали сами, — часто, пока файл не перестанут писать, а в тишине — редко. Редко смотрят, только
//! если обо всём расскажет система.
use super::Heard;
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

/// Что застал взгляд.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// То же, что и в прошлый раз.
    Same,
    /// Другое: может быть, его ещё пишут.
    Change,
}

#[derive(Debug)]
pub struct Looks {
    pace: LookPace,
    /// На что рассчитывать в тишине. Пока не сказали — только на себя.
    heard: Heard,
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
            heard: Heard::NotAll,
            last: None,
            left: LOOKS_TO_BELIEVE,
        }
    }

    /// Сроки сменились. Когда смотрели и ждут ли ещё перемен, от этого не меняется.
    pub const fn set_pace(&mut self, pace: LookPace) {
        self.pace = pace;
    }

    /// Обо всём ли расскажет система: нет — и в тишине смотрят часто.
    pub const fn rely_on(&mut self, heard: Heard) {
        self.heard = heard;
    }

    /// На диске что-то случилось.
    pub const fn hear_news(&mut self) {
        self.left = LOOKS_TO_BELIEVE;
    }

    /// Посмотрели. Перемену, о которой никто не сказал, проверяют так же скоро, как и ту, о которой сказали.
    pub const fn looked(&mut self, now: Instant, found: Found) {
        self.last = Some(now);
        self.left = self.left.saturating_sub(1);
        if matches!(found, Found::Change) && self.left == 0 {
            self.left = 1;
        }
    }

    /// Когда смотреть снова. `now` — ответ для того, кто ещё не смотрел.
    pub fn next(&self, now: Instant) -> Instant {
        let Some(last) = self.last else {
            return now;
        };
        let wait = if self.left > 0 || self.heard == Heard::NotAll {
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
        looks.rely_on(Heard::Everything);
        assert_eq!(looks.next(start), start, "первый — сразу");
        looks.looked(start, Found::Same);
        assert_eq!(looks.next(start), start + PACE.settling);
        let second = start + PACE.settling;
        looks.looked(second, Found::Same);
        assert_eq!(looks.next(second), second + PACE.quiet);
        // Новость посреди покоя: ждать нечего, срок частого взгляда уже прошёл.
        let news = second + Duration::from_secs(3);
        looks.hear_news();
        assert!(looks.next(news) < news);
        looks.looked(news, Found::Same);
        assert_eq!(looks.next(news), news + PACE.settling);
        // Файл пишут долго: каждая новость отодвигает покой, но чаще смотреть не заставляет.
        for step in 1..10 {
            looks.hear_news();
            looks.hear_news();
            let now = news + PACE.settling * step;
            assert_eq!(looks.next(now), now);
            looks.looked(now, Found::Same);
        }
        let last = news + PACE.settling * 10;
        looks.looked(last, Found::Same);
        assert_eq!(looks.next(last), last + PACE.quiet);
    }

    /// Новости не было, а взгляд застал другое: это могли и не дописать, поэтому второй взгляд скорый. И так, пока не увидят то же самое.
    #[test]
    fn a_change_nobody_told_about_is_looked_at_again_soon() {
        let start = Instant::now();
        let mut looks = Looks::new(PACE);
        looks.rely_on(Heard::Everything);
        looks.looked(start, Found::Change);
        for step in 1..5 {
            let now = start + PACE.settling * step;
            assert_eq!(looks.next(now), now, "взгляд {step}");
            looks.looked(now, Found::Change);
        }
        let settled = start + PACE.settling * 5;
        assert_eq!(looks.next(settled), settled);
        looks.looked(settled, Found::Same);
        assert_eq!(looks.next(settled), settled + PACE.quiet);
    }

    /// Система расскажет не обо всём — в тишине смотрят так же часто, как после новости.
    #[test]
    fn silence_means_nothing_where_not_everything_is_heard() {
        let start = Instant::now();
        let mut looks = Looks::new(PACE);
        for step in 0..5 {
            looks.looked(start + PACE.settling * step, Found::Same);
        }
        let last = start + PACE.settling * 4;
        assert_eq!(looks.next(last), last + PACE.settling);
        looks.rely_on(Heard::Everything);
        assert_eq!(looks.next(last), last + PACE.quiet);
        looks.rely_on(Heard::NotAll);
        assert_eq!(looks.next(last), last + PACE.settling);
    }
}
