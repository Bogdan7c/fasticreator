//! Показ движения: какой его миг виден, пока мышь стоит на плитке, и что проиграть по кнопке.
use crate::model::{
    motion::{Motion, MotionKind, MotionPlace},
    project::Clip,
    time::{TICKS_PER_SECOND, Time, TimeRange},
};

/// Сколько картинка стоит между повторами: движение видно вместе с покоем.
const REST: f64 = 0.6;
/// Дольше движение без конца не показывается: оно всё равно одинаковое.
const LONGEST: f64 = 4.0;
/// Запас вокруг движения, когда его проигрывают плеером.
const MARGIN: Time = Time::from_ticks(TICKS_PER_SECOND / 2);

/// Момент клипа, который показать через `seconds` после того, как мышь встала на плитку.
/// Движение играет по кругу.
pub(super) fn moment(kind: &MotionKind, seconds: f64, clip: Time) -> Time {
    let length = kind.length().map(|length| length.min(clip).as_secs_f64());
    let whole = clip.as_secs_f64();
    let round = |period: f64| seconds % period.max(0.01);
    let at = match (kind.place(), length) {
        (MotionPlace::In, Some(length)) => round(length + REST),
        // Уход начинается с покоя, а после него клипа не видно: пауза в конце короче.
        (MotionPlace::Out, Some(length)) => whole - length - REST / 2.0 + round(length + REST),
        _ => round(LONGEST),
    };
    let at = Time::try_from_secs_f64(at.max(0.0)).unwrap_or(Time::ZERO);
    // За последним мигом клипа переход из каталога уже кончился, и клип мелькнул бы целиком.
    at.min(Time::from_ticks(clip.ticks() - 1)).max(Time::ZERO)
}

/// Отрезок монтажа, на котором это движение видно.
pub(super) fn sample(motion: &Motion, clip: &Clip) -> TimeRange {
    sample_of(motion.kind(), clip)
}

pub(super) fn sample_of(kind: &MotionKind, clip: &Clip) -> TimeRange {
    let length = kind.length().map(|length| length.min(clip.duration()));
    let longest = Time::from_ticks((LONGEST * TICKS_PER_SECOND as f64) as i64);
    let length = length
        .map_or(longest, |length| plus(MARGIN, length))
        .ticks();
    let (start, end) = (clip.start(), clip.end());
    let (from, to) = match kind.place() {
        MotionPlace::In | MotionPlace::During => (start, plus(start, Time::from_ticks(length))),
        MotionPlace::Out => (Time::from_ticks(end.ticks().saturating_sub(length)), end),
    };
    TimeRange::assume(from.max(start), to.min(end))
}

/// Длительность из файла бывает любой, поэтому сложение упирается в край шкалы.
fn plus(time: Time, by: Time) -> Time {
    Time::from_ticks(time.ticks().saturating_add(by.ticks()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::motion::{Cycle, CycleKind, Edge, MovePreset, Subject};

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    fn fade(edge: Edge) -> MotionKind {
        MotionKind::Move {
            edge,
            movement: MovePreset::Fade.movement(Subject::Picture),
        }
    }

    #[test]
    fn a_hovered_motion_plays_in_a_circle_inside_its_clip() {
        let clip = seconds(5.0);
        assert_eq!(moment(&fade(Edge::In), 0.0, clip), Time::ZERO);
        assert_eq!(moment(&fade(Edge::In), 1.1 + 0.25, clip), seconds(0.25));
        // Уход показан вместе с покоем до него и пустотой после.
        let out = |at| moment(&fade(Edge::Out), at, clip).as_secs_f64();
        assert!((out(0.0) - 4.2).abs() < 1e-6 && out(1.0) > 4.99 && out(1.0) < 5.0);
        let pulse = MotionKind::Cycle(Cycle::new(CycleKind::Pulse, Subject::Picture));
        assert_eq!(moment(&pulse, 5.0, clip), seconds(1.0));
    }

    /// Клип короче своего движения: показ не уходит за его начало.
    #[test]
    fn a_short_clip_is_auditioned_too() {
        for at in [0.0, 0.3, 0.9] {
            assert!(moment(&fade(Edge::Out), at, seconds(0.2)) >= Time::ZERO);
        }
    }
}
