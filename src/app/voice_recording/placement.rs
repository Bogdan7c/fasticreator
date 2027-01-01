//! Куда на монтаже встаёт дубль.
//!
//! Человек говорит под то, что слышит. Поэтому дубль встаёт не туда, где его приняла карта, а
//! туда, где в тот момент был слышен монтаж: обе задержки, динамиков и микрофона, учтены.
use crate::engine::to_project_time;
use crate::model::project::TakePlace;
use crate::model::settings::FrameRate;
use crate::model::time::{Time, TimeRange};
use media_engine::recording::{Take, TakePart};
use std::time::{Duration, Instant};

/// Место монтажа, которое было слышно в этот момент.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::app) struct Heard {
    pub(in crate::app) position: Time,
    pub(in crate::app) at: Instant,
}

impl Heard {
    /// На сколько секунд `later` разошлось с ровным ходом от этой привязки.
    pub(super) fn drift(self, later: Self) -> f64 {
        let passed = later.at.saturating_duration_since(self.at).as_secs_f64();
        let moved = later.position.as_secs_f64() - self.position.as_secs_f64();
        (moved - passed).abs()
    }
}

/// Первый звук файла прозвучал в `captured_at`, а весь он длиной `length`. Дубль начинается с
/// `start`: всё, что раньше, спрятано под левым краем клипа. `None` — после начала ничего нет.
pub(super) fn place(
    start: Time,
    heard: Heard,
    (captured_at, length): (Instant, Time),
    rate: FrameRate,
) -> Option<TakePlace> {
    let file_start = heard.position.ticks() + ticks_between(heard.at, captured_at)?;
    let file_end = file_start.checked_add(length.ticks())?;
    let mut clip_start = start;
    if file_start > clip_start.ticks() {
        // Микрофон включился позже начала: клип встаёт на ближайший кадр после него.
        let frame = rate.frame_start_at(Time::from_ticks(file_start));
        clip_start = if frame.ticks() < file_start {
            frame.checked_add(rate.frame_duration()).ok()?
        } else {
            frame
        };
    }
    let clip_end = rate.frame_start_at(Time::from_ticks(file_end));
    if clip_end <= clip_start {
        return None;
    }
    Some(TakePlace {
        timeline: TimeRange::new(clip_start, clip_end).ok()?,
        source_start: Time::from_ticks(clip_start.ticks() - file_start),
    })
}

/// Места всех файлов дубля. Соседние заходят друг на друга, и граница встаёт на кадр, с которого начинается следующий. Файл, которому ничего не осталось, на монтаж не попадает.
pub(super) fn places(
    start: Time,
    heard: Heard,
    take: &Take,
    rate: FrameRate,
) -> Vec<(TakePart, TakePlace)> {
    let place_of = |part: &TakePart| {
        let begun = Duration::from_secs_f64(part.start.as_secs_f64());
        let captured_at = take.captured_at.checked_add(begun)?;
        place(
            start,
            heard,
            (captured_at, to_project_time(part.length)),
            rate,
        )
    };
    let mut placed: Vec<(TakePart, TakePlace)> = Vec::new();
    for part in &take.parts {
        let Some(place) = place_of(part) else {
            continue;
        };
        let begins = place.timeline.start();
        if let Some((_, former)) = placed.last_mut() {
            let end = former.timeline.end().min(begins);
            match TimeRange::new(former.timeline.start(), end) {
                Ok(range) if range.duration() > Time::ZERO => former.timeline = range,
                _ => drop(placed.pop()),
            }
        }
        placed.push((part.clone(), place));
    }
    placed
}

/// Сколько прошло от `from` до `to`; отрицательно, если `to` раньше.
fn ticks_between(from: Instant, to: Instant) -> Option<i64> {
    let ticks = |later: Instant, earlier: Instant| {
        let passed = later.duration_since(earlier).as_secs_f64();
        Time::try_from_secs_f64(passed).ok().map(Time::ticks)
    };
    if to >= from {
        ticks(to, from)
    } else {
        ticks(from, to).map(|passed| -passed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    fn placed(start: f64, heard: (f64, u64), captured: u64, length: f64) -> Option<[f64; 3]> {
        let base = Instant::now();
        let at = |milliseconds| base + Duration::from_millis(milliseconds);
        let heard = Heard {
            position: seconds(heard.0),
            at: at(heard.1),
        };
        let rate = FrameRate::whole(25).unwrap();
        let place = place(seconds(start), heard, (at(captured), seconds(length)), rate)?;
        let (start, end) = (place.timeline.start(), place.timeline.end());
        Some([start, end, place.source_start].map(|time| (time.as_secs_f64() * 1e4).round() / 1e4))
    }

    #[test]
    fn countdown_is_hidden_and_both_delays_are_removed() {
        // Файл начат в 1000 мс, монтаж с 10-й секунды стал слышен в 4120 мс.
        assert_eq!(
            placed(10.0, (10.0, 4120), 1000, 8.0),
            Some([10.0, 14.88, 3.12])
        );
        // Привязку сняли позже, уже на ходу: ответ тот же.
        assert_eq!(
            placed(10.0, (12.5, 6620), 1000, 8.0),
            Some([10.0, 14.88, 3.12])
        );
    }

    #[test]
    fn a_late_microphone_starts_on_the_next_frame() {
        assert_eq!(
            placed(2.0, (2.0, 1000), 1100, 3.0),
            Some([2.12, 5.08, 0.02])
        );
    }

    #[test]
    fn nothing_after_the_start_is_no_take() {
        assert_eq!(placed(10.0, (10.0, 4000), 1000, 2.9), None);
        assert_eq!(placed(10.0, (10.0, 4000), 1000, 3.01), None);
    }
}
