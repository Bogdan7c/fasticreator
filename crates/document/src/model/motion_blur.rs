//! Смаз движения: сколько времени клип «снимают» на один кадр и кто это решает.
use crate::model::inherit::inherits;
use std::ops::RangeInclusive;

/// Угол затвора в градусах: 360 — затвор открыт весь кадр, 180 — половину, как у кинокамеры.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShutterAngle(u16);

essence::essence! { struct ShutterAngle(own) }

impl ShutterAngle {
    /// Больше полного оборота — смаз длиннее самого кадра: так подчёркивают скорость.
    pub const LIMITS: RangeInclusive<u16> = 1..=720;
    /// Полный оборот.
    pub const TURN: u16 = 360;
    /// Половина кадра: привычный вид кино.
    pub const HALF_TURN: Self = Self(180);

    /// Угол за пределами встаёт на ближайший предел.
    pub fn new(degrees: u16) -> Self {
        Self(degrees.clamp(*Self::LIMITS.start(), *Self::LIMITS.end()))
    }

    pub const fn degrees(self) -> u16 {
        self.0
    }

    /// Какую часть кадра затвор открыт.
    pub fn share(self) -> f64 {
        f64::from(self.0) / f64::from(Self::TURN)
    }
}

impl Default for ShutterAngle {
    fn default() -> Self {
        Self::HALF_TURN
    }
}

/// Сколько самое большее мест клипа складывается в один смаз. Больше — глаже след у очень быстрого
/// движения и дольше кадр. Ручки в окне нет: число лежит в файле проекта, поэтому просмотр и экспорт
/// видят одно и то же.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlurSamples(u16);

essence::essence! { struct BlurSamples(own) }

impl BlurSamples {
    /// Меньше — след рассыпается на отдельные картинки, больше — разницы уже не видно.
    pub const LIMITS: RangeInclusive<u16> = 8..=128;

    pub fn new(samples: u16) -> Self {
        Self(samples.clamp(*Self::LIMITS.start(), *Self::LIMITS.end()))
    }

    pub const fn count(self) -> u16 {
        self.0
    }
}

impl Default for BlurSamples {
    fn default() -> Self {
        Self(96)
    }
}

/// Как принято в проекте. Выключенный смаз помнит свой угол.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MotionBlur {
    pub enabled: bool,
    pub angle: ShutterAngle,
    pub samples: BlurSamples,
}

essence::essence! {
    struct MotionBlur { enabled, angle, samples }
}

inherits!(MotionBlur { enabled, angle, samples; });

impl Default for MotionBlur {
    fn default() -> Self {
        Self {
            enabled: true,
            angle: ShutterAngle::default(),
            samples: BlurSamples::default(),
        }
    }
}

/// Как у отдельного клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClipBlur {
    /// Как принято в проекте.
    #[default]
    ByProject,
    Off,
    Own(ShutterAngle),
}

essence::essence! {
    enum ClipBlur { ByProject, Off, Own(part) }
}

impl ClipBlur {
    /// Каким затвором снят клип. `None` — он резкий.
    pub fn shutter(self, project: MotionBlur) -> Option<ShutterAngle> {
        match self {
            Self::ByProject => project.enabled.then_some(project.angle),
            Self::Off => None,
            Self::Own(angle) => Some(angle),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_follows_the_project_until_it_decides_itself() {
        let project = MotionBlur::default();
        let off = MotionBlur {
            enabled: false,
            ..project
        };
        let own = ShutterAngle::new(90);
        assert_eq!(
            ClipBlur::ByProject.shutter(project),
            Some(ShutterAngle::HALF_TURN)
        );
        assert_eq!(ClipBlur::ByProject.shutter(off), None);
        assert_eq!(ClipBlur::Off.shutter(project), None);
        assert_eq!(ClipBlur::Own(own).shutter(off), Some(own));
    }

    #[test]
    fn silly_numbers_are_brought_to_the_limits() {
        assert_eq!(ShutterAngle::new(0).degrees(), 1);
        assert_eq!(ShutterAngle::new(5_000).degrees(), 720);
        assert_eq!(ShutterAngle::new(90).share(), 0.25);
        assert_eq!(BlurSamples::new(0).count(), 8);
        assert_eq!(BlurSamples::new(9_999).count(), 128);
    }
}
