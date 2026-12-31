//! Как считать кадры впрок: раздел `[render_cache]` файла настроек.
use crate::engine::{
    ahead::{
        AheadRules,
        frames::{self, FrameRules, WhichFrames},
    },
    format_trials::FormatTrials,
};
use crate::preferences::described::described;
use media_engine::films::{FilmFormat, FilmQuality, FilmStyle};
use serde::{Deserialize, Serialize};
use std::{ops::RangeInclusive, time::Duration};

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct RenderCacheSettings {
        /// Считать ли, пока владелец занят другим.
        #[setting(choice().on(SettingsPage::RenderCache))]
        pub in_background: bool,
        /// Сколько секунд без правок ждать, прежде чем начать.
        #[setting(choice().within(Self::WAITS_SECONDS).on(SettingsPage::RenderCache))]
        pub start_after_seconds: u32,
        /// Какие кадры монтажа готовить впрок.
        #[setting(choice().on(SettingsPage::RenderCache))]
        pub frames: FrameChoice,
        /// С какой доли времени кадра, в процентах, компьютер считается не успевающим.
        #[setting(choice().within(Self::SLOW_PERCENTS).on(SettingsPage::RenderCache))]
        pub slow_percent: u32,
        /// Размер готовых кадров.
        #[setting(choice().on(SettingsPage::RenderCache))]
        pub size: FrameScale,
        /// Формат кадров. Без ключа его выбирает программа.
        #[setting(choice().one_of(FilmFormat::ALL.map(FilmFormat::key)).on(SettingsPage::RenderCache))]
        pub video: Option<FilmFormat>,
        /// Насколько точно хранить готовые кадры.
        #[setting(choice().on(SettingsPage::RenderCache))]
        pub quality: FilmQuality,
    }
}

/// Какие куски монтажа рисовать впрок.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameChoice {
    /// Никакие, и готовые не показывать.
    Off,
    /// Те, что компьютер не успевает показать вживую.
    Smart,
    Everything,
    /// Только те, о которых попросили.
    ByHand,
}

/// Размер готовых кадров.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameScale {
    AsProject,
    Half,
}

impl RenderCacheSettings {
    pub const WAITS_SECONDS: RangeInclusive<u32> = 1..=60;
    pub const SLOW_PERCENTS: RangeInclusive<u32> = 10..=100;

    /// Сколько ждать. Число за краем из файла встаёт на край.
    pub fn start_after(&self) -> Duration {
        let waits = Self::WAITS_SECONDS;
        let seconds = self.start_after_seconds;
        Duration::from_secs(seconds.clamp(*waits.start(), *waits.end()).into())
    }

    /// Те же настройки языком движка.
    pub fn rules(&self) -> AheadRules {
        let shares = Self::SLOW_PERCENTS;
        AheadRules {
            in_background: self.in_background,
            format: self.video,
            quality: self.quality,
            frames: FrameRules {
                which: match self.frames {
                    FrameChoice::Off => WhichFrames::Nothing,
                    FrameChoice::Smart => WhichFrames::WhatIsSlow,
                    FrameChoice::Everything => WhichFrames::Everything,
                    FrameChoice::ByHand => WhichFrames::OnlyAsked,
                },
                slow_percent: self.slow_percent.clamp(*shares.start(), *shares.end()),
                scale: match self.size {
                    FrameScale::AsProject => frames::FrameScale::AsMontage,
                    FrameScale::Half => frames::FrameScale::Half,
                },
            },
        }
    }

    /// Чем писать следующий кусок.
    pub fn style(&self, trials: &FormatTrials) -> FilmStyle {
        self.rules().style(trials)
    }
}

impl Default for RenderCacheSettings {
    fn default() -> Self {
        Self {
            in_background: true,
            start_after_seconds: 2,
            frames: FrameChoice::Smart,
            slow_percent: 70,
            size: FrameScale::AsProject,
            video: None,
            quality: FilmQuality::Balanced,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::format_trials::Verdict, test_support::TempDir};
    use media_engine::timeline::PixelSize;

    #[test]
    fn the_file_is_read_and_silly_numbers_are_corrected() {
        let read = |text: &str| toml::from_str::<RenderCacheSettings>(text);
        assert_eq!(read("").unwrap(), RenderCacheSettings::default());
        let settings = read("in_background = false\nvideo = \"prores-422\"\nquality = \"high\"");
        let settings = settings.unwrap();
        assert_eq!(settings.video, Some(FilmFormat::ProRes));
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(read(&text).unwrap(), settings);
        let hasty = read("start_after_seconds = 0").unwrap();
        assert_eq!(hasty.start_after(), Duration::from_secs(1));
        assert!(read("video = \"betamax\"").is_err());
    }

    #[test]
    fn slowness_and_size_follow_the_settings() {
        let settings = RenderCacheSettings {
            slow_percent: 3,
            size: FrameScale::Half,
            ..RenderCacheSettings::default()
        };
        let settings = settings.rules().frames;
        let usual = RenderCacheSettings::default().rules().frames;
        let frame = Duration::from_millis(40);
        assert_eq!(settings.slow_after(frame), Duration::from_millis(4));
        assert_eq!(usual.slow_after(frame), Duration::from_millis(28));
        let size = |width, height| PixelSize { width, height };
        assert_eq!(settings.frame_size(size(8192, 4320)), size(4096, 2160));
        assert_eq!(settings.frame_size(size(1918, 1078)), size(958, 538));
        assert_eq!(usual.frame_size(size(1918, 1078)), size(1918, 1078));
    }

    #[test]
    fn a_chosen_format_is_kept_and_auto_avoids_what_failed() {
        let home = TempDir::new("render-cache-style");
        let trials = FormatTrials::within(home.path().to_owned(), "card");
        trials.remember(FilmFormat::Hevc, Verdict::Fails);
        let auto = RenderCacheSettings::default();
        assert_eq!(auto.style(&trials).format, FilmFormat::Av1);
        let chosen = RenderCacheSettings {
            video: Some(FilmFormat::Hevc),
            ..auto
        };
        assert_eq!(chosen.style(&trials).format, FilmFormat::Hevc);
    }
}
