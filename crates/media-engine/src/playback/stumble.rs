//! Заминки на экране: картинка идущей игры простояла дольше, чем длится кадр.
//!
//! Счёт пропавших кадров ([`super::skips`]) этого не видит, когда монтаж стоит вместе с картинкой: замершая программа
//! лишает звука и карту, часы звука после этого отступают, и ни один кадр не пропущен. Поэтому меряют само время между
//! кадрами, которые забирало окно.
use crate::journal::{Stumble, WhyStood};
use std::time::{Duration, Instant};

/// Кадр идущей игры, который окно забирает сейчас.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shown {
    pub(super) now: Instant,
    /// Когда за кадр взялись и когда процессор его дорисовал.
    pub(super) ordered: Instant,
    pub(super) finished: Instant,
    /// Готовый кадр уже ждал окно дольше кадра.
    pub(super) is_window_away: bool,
    /// Перестановки часов звука: сколько их было и на сколько в последний раз; больше нуля — время отступило.
    pub(super) sound_jumps: (u64, i64),
    /// Сколько кадр стоит на экране на этой скорости.
    pub(super) lasts: Duration,
}

#[derive(Clone, Copy, Debug)]
struct Previous {
    at: Instant,
    sound_jumps: u64,
}

/// Помнит прошлый кадр игры. Прыжок человека и остановку ему называет владелец: [`forget`](Self::forget).
#[derive(Default)]
pub(super) struct StumbleWatch {
    previous: Option<Previous>,
    visited: Option<Instant>,
    /// Самый долгий перерыв между приходами окна после прошлого кадра. Одного последнего прихода мало: проснувшись,
    /// окно успевает прийти до того, как подойдёт мгновение следующего кадра.
    absence: Duration,
}

impl StumbleWatch {
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }

    /// Окно пришло за кадром: есть новый или нет, неважно.
    pub(super) fn visit(&mut self, now: Instant) {
        if let Some(visited) = self.visited.replace(now) {
            self.absence = self.absence.max(now.saturating_duration_since(visited));
        }
    }

    /// Простоя короче кадра глазом не отличить: окно и монтаж тикают вразнобой.
    pub(super) fn shown(&mut self, shown: &Shown) -> Option<Stumble> {
        let now = Previous {
            at: shown.now,
            sound_jumps: shown.sound_jumps.0,
        };
        let absence = std::mem::take(&mut self.absence);
        let previous = self.previous.replace(now)?;
        let stood = shown.now.saturating_duration_since(previous.at);
        let by = stood.saturating_sub(shown.lasts);
        if by < shown.lasts {
            return None;
        }
        let is_window_absent = shown.is_window_away || absence >= by / 2;
        let why = why(previous, shown, is_window_absent);
        Some(Stumble { by, why })
    }
}

/// Кого не было на месте, видно по окну и часам звука; когда оба на месте — по тому, на что ушло время этого кадра.
fn why(previous: Previous, shown: &Shown, is_window_absent: bool) -> WhyStood {
    let (jumps, last) = shown.sound_jumps;
    let is_sound_back = jumps > previous.sound_jumps && last > 0;
    match (is_window_absent, is_sound_back) {
        (true, true) => WhyStood::EditorStood,
        (true, false) => WhyStood::WindowAway,
        (false, true) => WhyStood::SoundStopped,
        (false, false) => {
            let untouched = shown.ordered.saturating_duration_since(previous.at);
            let drawing = shown
                .finished
                .saturating_duration_since(shown.ordered.max(previous.at));
            let ready = shown
                .now
                .saturating_duration_since(shown.finished.max(previous.at));
            if drawing >= untouched.max(ready) {
                WhyStood::Drawing
            } else if untouched >= ready {
                WhyStood::PictureBusy
            } else {
                WhyStood::Unknown
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::clock::{AudioClock, Clock};
    use crate::time::MediaTime;
    use std::sync::Arc;

    const LASTS: Duration = Duration::from_millis(33);

    /// Кадр, забранный на миллисекунде `now`; нарисован задолго.
    fn shown(start: Instant, now: u64) -> Shown {
        let at = |milliseconds| start + Duration::from_millis(milliseconds);
        Shown {
            now: at(now),
            ordered: at(now.saturating_sub(60)),
            finished: at(now.saturating_sub(55)),
            is_window_away: false,
            sound_jumps: (0, 0),
            lasts: LASTS,
        }
    }

    /// Кадр на 100 мс и следующий через `stood` мс; окно всё это время приходит каждые 16 мс.
    fn stumble(stood: u64, next: impl FnOnce(Shown) -> Shown) -> Option<Stumble> {
        let start = Instant::now();
        let mut watch = StumbleWatch::default();
        watch.visit(start + Duration::from_millis(100));
        assert_eq!(watch.shown(&shown(start, 100)), None, "сравнить не с чем");
        for milliseconds in (100..=100 + stood).step_by(16) {
            watch.visit(start + Duration::from_millis(milliseconds));
        }
        watch.shown(&next(shown(start, 100 + stood)))
    }

    /// Заморозка всего процесса, как в настоящем журнале: кадр на 33,894 с, потом тишина; на 34,259 с часы звука
    /// отступили на 340 мс, на 34,260 с окно пришло, а следующий кадр забрало только на 34,277 с. Ни один кадр не
    /// пропущен, а картинка стояла 350 мс.
    #[test]
    fn a_frozen_process_is_a_stumble_even_though_no_frame_is_lost() {
        let audio = Arc::new(AudioClock::new());
        let clock = Clock::Sound {
            from: MediaTime::ZERO,
            clock: audio.clone(),
            rate: 1.0,
        };
        let start = Instant::now();
        let at = |milliseconds| start + Duration::from_millis(milliseconds);
        let latency = Duration::from_millis(20);
        audio.report(Duration::ZERO, at(0), latency);
        let mut watch = StumbleWatch::default();
        watch.visit(at(894));
        let before = Shown {
            sound_jumps: clock.jumps(),
            ..shown(start, 894)
        };
        assert_eq!(watch.shown(&before), None);
        // Карта молчала всё время заморозки: сыграно столько же, сколько к её началу.
        audio.report(Duration::from_millis(894), at(1234), latency);
        assert_eq!(clock.jumps(), (1, 340_000_000));
        watch.visit(at(1260));
        watch.visit(at(1277));
        let resumed = Shown {
            sound_jumps: clock.jumps(),
            ..shown(start, 1277)
        };
        let expected = Stumble {
            by: Duration::from_millis(350),
            why: WhyStood::EditorStood,
        };
        assert_eq!(watch.shown(&resumed), Some(expected));
    }

    #[test]
    fn frames_that_come_on_time_are_not_a_stumble() {
        for stood in [17, 33, 50, 65] {
            assert_eq!(stumble(stood, |shown| shown), None, "{stood} мс");
        }
    }

    #[test]
    fn a_stumble_names_who_was_missing() {
        let why = |next: fn(Shown) -> Shown| stumble(333, next).map(|stumble| stumble.why);
        // Окна не было почти всё это время.
        let start = Instant::now();
        let mut watch = StumbleWatch::default();
        watch.visit(start);
        watch.shown(&shown(start, 100));
        watch.visit(start + Duration::from_millis(430));
        let stood = watch.shown(&shown(start, 433)).map(|stumble| stumble.why);
        assert_eq!(stood, Some(WhyStood::WindowAway));
        assert_eq!(
            why(|shown| Shown {
                is_window_away: true,
                ..shown
            }),
            Some(WhyStood::WindowAway)
        );
        assert_eq!(
            why(|shown| Shown {
                sound_jumps: (1, 300_000_000),
                ..shown
            }),
            Some(WhyStood::SoundStopped)
        );
        // Часы ушли вперёд: этим заминку не объяснить, хотя прыжок был.
        assert_eq!(
            why(|shown| Shown {
                sound_jumps: (1, -300_000_000),
                ordered: shown.now - Duration::from_millis(330),
                finished: shown.now - Duration::from_millis(325),
                ..shown
            }),
            Some(WhyStood::Unknown)
        );
        assert_eq!(
            why(|shown| Shown {
                ordered: shown.now - Duration::from_millis(320),
                finished: shown.now - Duration::from_millis(2),
                ..shown
            }),
            Some(WhyStood::Drawing)
        );
        assert_eq!(
            why(|shown| Shown {
                ordered: shown.now - Duration::from_millis(20),
                finished: shown.now - Duration::from_millis(2),
                ..shown
            }),
            Some(WhyStood::PictureBusy)
        );
    }

    #[test]
    fn a_jump_of_the_person_starts_the_count_over() {
        let start = Instant::now();
        let mut watch = StumbleWatch::default();
        watch.shown(&shown(start, 100));
        watch.forget();
        assert_eq!(watch.shown(&shown(start, 2000)), None);
    }
}
