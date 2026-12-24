//! Как считать кадры впрок: раздел `[render_cache]` файла настроек.
use crate::engine::format_trials::FormatTrials;
use media_engine::films::{FilmFormat, FilmQuality, FilmStyle};
use serde::{Deserialize, Serialize};
use std::{ops::RangeInclusive, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RenderCacheSettings {
    /// Считать ли, пока владелец занят другим.
    pub in_background: bool,
    /// Сколько секунд без правок ждать, прежде чем начать.
    pub start_after_seconds: u32,
    /// Формат кадров. Без ключа его выбирает программа.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<FilmFormat>,
    pub quality: FilmQuality,
}

impl RenderCacheSettings {
    pub const WAITS_SECONDS: RangeInclusive<u32> = 1..=60;

    /// Сколько ждать. Число за краем из файла встаёт на край.
    pub fn start_after(&self) -> Duration {
        let waits = Self::WAITS_SECONDS;
        let seconds = self.start_after_seconds;
        Duration::from_secs(seconds.clamp(*waits.start(), *waits.end()).into())
    }

    /// Чем писать следующий кусок.
    pub fn style(&self, trials: &FormatTrials) -> FilmStyle {
        FilmStyle {
            format: self.video.unwrap_or_else(|| trials.best()),
            quality: self.quality,
        }
    }
}

impl Default for RenderCacheSettings {
    fn default() -> Self {
        Self {
            in_background: true,
            start_after_seconds: 2,
            video: None,
            quality: FilmQuality::Balanced,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::format_trials::Verdict, test_support::TempDir};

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
    fn a_chosen_format_is_kept_and_auto_avoids_what_failed() {
        let home = TempDir::new("render-cache-style");
        let mut trials = FormatTrials::within(home.path().to_owned(), "card");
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
