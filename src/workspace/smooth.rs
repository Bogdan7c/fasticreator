//! Как рисовать плавные кадры: раздел `[smooth_motion]` файла настроек.
use crate::preferences::described::described;
use media_engine::smooth::SmoothLook;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct SmoothSettings {
        /// Длинная сторона кадра, на котором сеть ищет движение. Мельче — быстрее, но мелкие быстрые вещи теряются.
        #[setting(choice().within(Self::DETAILS).on(SettingsPage::SmoothMotion))]
        pub detail: u32,
        /// Какую долю кадра открыт затвор, в процентах: длина смаза на ускорении. Половина — как в кино.
        #[setting(choice().within(Self::SHUTTERS).on(SettingsPage::SmoothMotion))]
        pub shutter: f32,
        /// Из скольких кадров складывать смаз.
        #[setting(choice().within(Self::SAMPLES).on(SettingsPage::SmoothMotion))]
        pub samples: u32,
        /// Искать ли склейки внутри файла: через них не рисуют.
        #[setting(choice().on(SettingsPage::SmoothMotion))]
        pub find_cuts: bool,
        /// Во сколько раз склейка резче соседних перемен.
        #[setting(choice().within(media_engine::smooth::CUT_JUMPS))]
        pub cut_jump: f32,
        /// Сколько одинаковых кадров подряд считать повтором, а не остановкой. Ноль — повторов не искать.
        #[setting(choice().within(Self::REPEATS).on(SettingsPage::SmoothMotion))]
        pub repeats: u32,
    }
}

impl SmoothSettings {
    /// Мельче сеть не различит людей на общем плане, а крупнее Full HD не помещается в одно задание видеокарты.
    pub const DETAILS: RangeInclusive<u32> = 480..=1920;
    pub const SHUTTERS: RangeInclusive<f32> = 0.0..=100.0;
    pub const SAMPLES: RangeInclusive<u32> = 2..=media_engine::smooth::MOST_SAMPLES;
    pub const REPEATS: RangeInclusive<u32> = 0..=media_engine::smooth::MOST_REPEATS;

    pub fn look(&self) -> SmoothLook {
        SmoothLook {
            longest: self
                .detail
                .clamp(*Self::DETAILS.start(), *Self::DETAILS.end()),
            samples: self.samples,
            cut_jump: if self.find_cuts { self.cut_jump } else { 0.0 },
            repeats: self.repeats,
        }
        .limited()
    }

    /// Доля кадра от нуля до единицы.
    pub fn shutter(&self) -> f32 {
        let shutter = if self.shutter.is_finite() {
            self.shutter
        } else {
            Self::default().shutter
        };
        shutter.clamp(*Self::SHUTTERS.start(), *Self::SHUTTERS.end()) / 100.0
    }
}

impl Default for SmoothSettings {
    fn default() -> Self {
        let look = SmoothLook::default();
        Self {
            detail: look.longest,
            shutter: 50.0,
            samples: look.samples,
            find_cuts: true,
            cut_jump: look.cut_jump,
            repeats: look.repeats,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silly_numbers_are_limited_and_cuts_can_be_ignored() {
        let text = "detail = 9\nshutter = 900\nsamples = 0\nrepeats = 99\nfind_cuts = false\n";
        let settings: SmoothSettings = toml::from_str(text).unwrap();
        let look = settings.look();
        assert_eq!((look.longest, look.samples), (480, 2));
        assert_eq!(look.repeats, *SmoothSettings::REPEATS.end());
        assert_eq!(look.cut_jump, 0.0);
        assert_eq!(settings.shutter(), 1.0);
        assert!(SmoothSettings::default().look().cut_jump > 1.0);
        // Опечатка не теряется молча.
        assert!(toml::from_str::<SmoothSettings>("shuter = 3").is_err());
    }
}
