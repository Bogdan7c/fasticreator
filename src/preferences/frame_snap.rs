//! Прилипание в кадре: раздел `[frame_snap]` файла настроек.
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// Своего поля в окне нет у расстояния и промежутков: переключателя хватает почти всем.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FrameSnapSettings {
    /// Липнет ли то, что ведут рукой, к краям и серединам. С зажатым Ctrl — наоборот.
    pub on: bool,
    /// Находить ли равные промежутки между клипами в ряд.
    pub gaps: bool,
    /// С какого расстояния липнет, в точках экрана.
    reach: f32,
}

impl FrameSnapSettings {
    /// Дальше клип уже нельзя было бы поставить туда, куда хочется.
    const REACH: RangeInclusive<f32> = 1.0..=40.0;

    /// Нелепое число из файла прижато к пределам.
    pub fn reach(self) -> f32 {
        if self.reach.is_finite() {
            self.reach.clamp(*Self::REACH.start(), *Self::REACH.end())
        } else {
            Self::default().reach
        }
    }

    pub fn is_usual(&self) -> bool {
        *self == Self::default()
    }

    /// Пока зажат Ctrl, прилипание работает наоборот.
    #[must_use]
    pub const fn reversed(self) -> Self {
        Self {
            on: !self.on,
            ..self
        }
    }
}

impl Default for FrameSnapSettings {
    fn default() -> Self {
        Self {
            on: true,
            gaps: true,
            reach: 7.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silly_distance_is_held_to_the_limits() {
        let of = |reach| FrameSnapSettings {
            reach,
            ..FrameSnapSettings::default()
        };
        assert_eq!(of(0.0).reach(), 1.0);
        assert_eq!(of(1e9).reach(), 40.0);
        assert_eq!(of(f32::NAN).reach(), 7.0);
        assert!(!of(3.0).is_usual());
    }
}
