//! Готовые кривые скорости. Это обычные точки: дальше их правят как свои.
use super::{SpeedCurve, SpeedPoint, SpeedRamp};
use crate::model::{
    keyframe::EasingPreset,
    project::{ClipMotion, Speed},
    time::{Time, TimeSpan},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeedPreset {
    /// Обычный ход, замедление на главном, снова обычный.
    SlowMoment,
    /// Быстро, резкое торможение на главном, снова быстро.
    SpeedRamp,
    RampUp,
    RampDown,
    /// Рывок в начале: клип влетает в монтаж.
    RushIn,
    /// Рывок в конце: пара к началу следующего клипа.
    RushOut,
}

/// Место на клипе, которое выбрал человек: главное в клипе происходит здесь.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Focus {
    /// Не выбрано: берётся середина.
    Middle,
    /// Доля материала, как её видит зритель: 0 — начало клипа, 1 — конец.
    At(f64),
}

/// Ближе к краю клипа замедлению с переходами не поместиться.
const FOCUS_RANGE: std::ops::RangeInclusive<f64> = 0.2..=0.8;
/// Какую часть соседнего участка занимает переход.
const RAMP_SHARE: f64 = 0.35;

impl SpeedPreset {
    pub const ALL: [Self; 6] = [
        Self::SlowMoment,
        Self::SpeedRamp,
        Self::RampUp,
        Self::RampDown,
        Self::RushIn,
        Self::RushOut,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::SlowMoment => "Slow moment",
            Self::SpeedRamp => "Speed ramp",
            Self::RampUp => "Ramp up",
            Self::RampDown => "Ramp down",
            Self::RushIn => "Rush in",
            Self::RushOut => "Rush out",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::SlowMoment => "Normal, slow at the playhead, normal again",
            Self::SpeedRamp => "Fast, sudden slow motion at the playhead, fast again",
            Self::RampUp => "From slow motion to fast",
            Self::RampDown => "From fast to slow motion",
            Self::RushIn => "Starts fast and settles to normal",
            Self::RushOut => "Speeds up into the next clip",
        }
    }

    /// Скорость с начала клипа и дальше — с какой доли материала какая.
    fn sections(self, focus: Focus) -> (f32, Vec<(f64, f32)>) {
        /// Половина замедленного материала.
        const HALF: f64 = 0.12;
        let main = match focus {
            Focus::Middle => 0.5,
            Focus::At(share) => share.clamp(*FOCUS_RANGE.start(), *FOCUS_RANGE.end()),
        };
        match self {
            Self::SlowMoment => (1.0, vec![(main - HALF, 0.3), (main + HALF, 1.0)]),
            Self::SpeedRamp => (4.0, vec![(main - HALF, 0.4), (main + HALF, 4.0)]),
            Self::RampUp => (0.5, vec![(main, 3.0)]),
            Self::RampDown => (3.0, vec![(main, 0.5)]),
            Self::RushIn => (6.0, vec![(0.3, 1.0)]),
            Self::RushOut => (1.0, vec![(0.7, 6.0)]),
        }
    }

    /// Кривая для клипа, который показывает `material`. Если клип идёт назад, начало для
    /// зрителя у него в конце материала.
    pub fn curve(self, material: TimeSpan, motion: ClipMotion, focus: Focus) -> SpeedCurve {
        let (first, rest) = self.sections(focus);
        let speed = |times: f32| Speed::from_multiplier(times).unwrap_or(Speed::NORMAL);
        let mut shares: Vec<f64> = rest.iter().map(|(share, _)| *share).collect();
        let mut speeds: Vec<Speed> = std::iter::once(first)
            .chain(rest.iter().map(|(_, times)| *times))
            .map(speed)
            .collect();
        if motion == ClipMotion::Reverse {
            shares.reverse();
            shares.iter_mut().for_each(|share| *share = 1.0 - *share);
            speeds.reverse();
        }
        let whole = material.duration().ticks() as f64;
        let ticks = |share: f64| Time::from_ticks((whole * share).round() as i64);
        let edge = |index: usize| match index {
            0 => 0.0,
            index => shares.get(index - 1).copied().unwrap_or(1.0),
        };
        let points = shares.iter().enumerate().map(|(index, share)| SpeedPoint {
            at: Time::from_ticks(material.start().ticks() + ticks(*share).ticks()),
            speed: speeds[index + 1],
            ramp: SpeedRamp {
                before: ticks((share - edge(index)) * RAMP_SHARE),
                after: ticks((edge(index + 2) - share) * RAMP_SHARE),
                easing: EasingPreset::SmoothBoth.easing(),
            },
        });
        let points: Vec<SpeedPoint> = points.collect();
        // В материале без длины все точки сошлись бы в одну, а такой проект уже не открыть.
        if points.windows(2).any(|pair| pair[0].at >= pair[1].at) {
            return Speed::NORMAL.into();
        }
        SpeedCurve::assembled(speeds[0], points)
    }
}
