//! Из-за чего пропали кадры. Между двумя нарисованными кадрами поток картинки рисовал первый из них, ждал, пока окно
//! освободит место впрок, и занимался другим. Пропавший кадр относят к тому, что шло, когда настало его мгновение.
use crate::journal::{Skip, WhySkipped};
use std::time::{Duration, Instant};
use trace::{FrameId, JobId};

/// Мгновение и последний кадр, чья очередь на экран к нему настала.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mark {
    pub(super) at: Instant,
    pub(super) due: i64,
}

/// Как идут кадры на нынешней скорости.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stride {
    /// На сколько номеров отстоит следующий кадр. Меньше нуля — игра идёт назад.
    pub(super) by: i64,
    /// Сколько один кадр остаётся на экране.
    pub(super) lasts: Duration,
}

/// Последний нарисованный кадр игры и то, что было после него.
#[derive(Clone, Copy, Debug)]
pub(super) struct LastFrame {
    pub(super) index: i64,
    pub(super) frame: Option<FrameId>,
    /// Работа над ним. Уборка за видеокартой после кадра в журнале принадлежит ей же.
    pub(super) work: Option<JobId>,
    /// Когда за него взялись и когда закончили.
    pub(super) ordered: Mark,
    pub(super) drawn: Mark,
    /// `None` — место впрок после него не кончалось.
    pub(super) room: Option<Room>,
}

/// Окно забрало кадр, и впрок снова можно рисовать.
#[derive(Clone, Copy, Debug)]
pub(super) struct Room {
    pub(super) since: Mark,
    /// Отсутствие окна, если до этого его ждали дольше обычного.
    pub(super) window_away: Option<JobId>,
}

impl LastFrame {
    /// Раскладывает по причинам `missed` кадров, пропавших между этим кадром и следующим, за который взялись в `next`.
    pub(super) fn skips_before(
        &self,
        next: Mark,
        missed: u64,
        stride: Stride,
    ) -> impl Iterator<Item = Skip> {
        let room = self.room.map_or(self.drawn, |room| room.since);
        let window_away = self.room.and_then(|room| room.window_away);
        let thread_away = WhySkipped::ThreadAway {
            from: room.at,
            until: next.at,
            after: self.work,
        };
        let stretches = [
            (self.ordered, self.drawn, WhySkipped::Drawing(self.frame)),
            (self.drawn, room, WhySkipped::WindowAway(window_away)),
            (room, next, thread_away),
        ];
        let mut told = 0;
        let mut leapt = 0;
        let skips = stretches.map(|(from, until, why)| {
            // Часы могли и отступить: однажды пропавший кадр второй раз не считают.
            let passed = self.passed_by(until, stride).clamp(told, missed);
            let lost = passed - told;
            told = passed;
            let frames = lost.min(most_frames(from, until, stride));
            leapt += lost - frames;
            Skip { frames, why }
        });
        let by_clock = Skip {
            frames: leapt,
            why: WhySkipped::ClockLeapt { by: next.at },
        };
        let skips = skips.into_iter().chain([by_clock]);
        skips.filter(|skip| skip.frames > 0)
    }

    /// Сколько кадров подряд после этого уже должны были показать к мгновению `mark`.
    fn passed_by(&self, mark: Mark, stride: Stride) -> u64 {
        let ahead = (mark.due - self.index) / stride.by;
        u64::try_from(ahead).unwrap_or_default()
    }
}

/// Больше кадров за это время пройти не могло, как бы долго ни стоял поток: остальные унёс прыжок часов.
fn most_frames(from: Mark, until: Mark, stride: Stride) -> u64 {
    let passed = until.at.saturating_duration_since(from.at);
    let whole = passed.as_nanos() / stride.lasts.as_nanos().max(1);
    // Первый из них мог подойти к концу ещё до начала отрезка.
    u64::try_from(whole).unwrap_or(u64::MAX).saturating_add(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORWARD: Stride = Stride {
        by: 1,
        lasts: Duration::from_millis(33),
    };

    /// Кадр 10, за который взялись в `ordered`, а закончили в `drawn`: миллисекунды и кадр на экране.
    fn frame_ten(start: Instant, ordered: (u64, i64), drawn: (u64, i64)) -> LastFrame {
        LastFrame {
            index: 10,
            frame: Some(FrameId::new(7)),
            work: Some(JobId::new(5)),
            ordered: mark(start, ordered),
            drawn: mark(start, drawn),
            room: None,
        }
    }

    fn mark(start: Instant, (milliseconds, due): (u64, i64)) -> Mark {
        Mark {
            at: start + Duration::from_millis(milliseconds),
            due,
        }
    }

    /// Сколько кадров и по какой причине: имя отрезка вместо его времени.
    fn told(skips: impl Iterator<Item = Skip>) -> Vec<(u64, &'static str)> {
        skips
            .map(|skip| {
                let why = match skip.why {
                    WhySkipped::Drawing(frame) => {
                        assert_eq!(frame, Some(FrameId::new(7)));
                        "рисовали"
                    }
                    WhySkipped::TakenLate(_) => "забрали поздно",
                    WhySkipped::WindowAway(_) => "ждали окна",
                    WhySkipped::ThreadAway { .. } => "поток отсутствовал",
                    WhySkipped::ClockLeapt { .. } => "часы прыгнули",
                };
                (skip.frames, why)
            })
            .collect()
    }

    #[test]
    fn a_lost_frame_is_charged_to_what_was_going_on_at_its_moment() {
        let start = Instant::now();
        // Кадр рисовали 330 мс: его время и время ещё восьми прошло.
        let slow = frame_ten(start, (0, 9), (330, 18));
        let skips = slow.skips_before(mark(start, (331, 19)), 8, FORWARD);
        assert_eq!(told(skips), [(8, "рисовали")]);

        // Рисовали мгновенно, но запас лежал полный, а окно пришло через треть секунды.
        let mut quick = frame_ten(start, (0, 8), (1, 8));
        quick.room = Some(Room {
            since: mark(start, (331, 18)),
            window_away: Some(JobId::new(3)),
        });
        let next = mark(start, (335, 18));
        let skips: Vec<_> = quick.skips_before(next, 7, FORWARD).collect();
        let away = WhySkipped::WindowAway(Some(JobId::new(3)));
        assert_eq!(
            skips,
            [Skip {
                frames: 7,
                why: away
            }]
        );

        // Место было, а поток до следующего кадра добрался нескоро. Виноват не прошлый кадр.
        let idle = frame_ten(start, (0, 10), (1, 10));
        let next = mark(start, (331, 20));
        let skips: Vec<_> = idle.skips_before(next, 9, FORWARD).collect();
        let why = WhySkipped::ThreadAway {
            from: idle.drawn.at,
            until: next.at,
            after: Some(JobId::new(5)),
        };
        assert_eq!(skips, [Skip { frames: 9, why }]);
    }

    #[test]
    fn every_lost_frame_is_charged_once() {
        let start = Instant::now();
        let mut last = frame_ten(start, (0, 10), (100, 13));
        last.room = Some(Room {
            since: mark(start, (200, 16)),
            window_away: None,
        });
        let skips = last.skips_before(mark(start, (300, 19)), 8, FORWARD);
        let expected = [
            (3, "рисовали"),
            (3, "ждали окна"),
            (2, "поток отсутствовал"),
        ];
        assert_eq!(told(skips), expected);
        // Часы отступили: до кадра 13 дошли однажды.
        last.room = Some(Room {
            since: mark(start, (200, 11)),
            window_away: None,
        });
        let skips = last.skips_before(mark(start, (300, 14)), 3, FORWARD);
        assert_eq!(told(skips), [(3, "рисовали")]);
    }

    /// За три миллисекунды шесть кадров не проходят: это прыгнули часы, и ни рисование, ни окно ни при чём.
    #[test]
    fn a_leap_of_the_clock_is_nobody_s_fault() {
        let start = Instant::now();
        let last = frame_ten(start, (0, 10), (3, 16));
        let skips = last.skips_before(mark(start, (4, 17)), 6, FORWARD);
        assert_eq!(told(skips), [(1, "рисовали"), (5, "часы прыгнули")]);
    }

    /// Назад и через кадр счёт тот же.
    #[test]
    fn the_direction_and_the_speed_do_not_matter() {
        let start = Instant::now();
        let backward = Stride { by: -2, ..FORWARD };
        let slow = frame_ten(start, (0, 11), (330, -8));
        let skips = slow.skips_before(mark(start, (331, -8)), 8, backward);
        assert_eq!(told(skips), [(8, "рисовали")]);
    }
}
