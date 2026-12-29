//! Запись движения рукой: раздел `[recording]` файла настроек.
use super::described::described;
use crate::model::{project::HandCare, time::Time};
use serde::{Deserialize, Serialize};

described! {
    /// Как движение руки становится ключами.
    #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct RecordingSettings {
        /// На сколько секунд в обе стороны сглаживается дрожь руки.
        #[setting(choice().within(0.0..=Self::LIMITS.smoothing_seconds))]
        pub smoothing_seconds: f32,
        /// Насколько ключам можно отойти от руки, в процентах хода ползунка: чем больше, тем их меньше.
        #[setting(choice().within(0.0..=Self::LIMITS.looseness_percent))]
        pub looseness_percent: f32,
        /// Ждать ли следующего дубля, не нажимая кнопку снова.
        #[setting(choice())]
        pub stays_armed: bool,
        /// Возвращать ли курсор туда, где дубль начался.
        #[setting(choice())]
        pub returns_to_start: bool,
    }
}

impl Default for RecordingSettings {
    fn default() -> Self {
        Self {
            smoothing_seconds: 0.12,
            looseness_percent: 0.5,
            stays_armed: false,
            returns_to_start: true,
        }
    }
}

impl RecordingSettings {
    /// Дальше от движения руки уже ничего не осталось бы.
    pub const LIMITS: Self = Self {
        smoothing_seconds: 1.0,
        looseness_percent: 5.0,
        stays_armed: true,
        returns_to_start: true,
    };

    /// Нелепые числа из файла прижаты к пределам.
    pub fn care(self) -> HandCare {
        let usual = Self::default();
        let within = |value: f32, most: f32, usual: f32| {
            if value.is_finite() {
                value.clamp(0.0, most)
            } else {
                usual
            }
        };
        let smoothing = within(
            self.smoothing_seconds,
            Self::LIMITS.smoothing_seconds,
            usual.smoothing_seconds,
        );
        let looseness = within(
            self.looseness_percent,
            Self::LIMITS.looseness_percent,
            usual.looseness_percent,
        );
        HandCare {
            smoothing: Time::try_from_secs_f64(f64::from(smoothing)).unwrap_or(Time::ZERO),
            looseness: looseness / 100.0,
        }
    }
}
