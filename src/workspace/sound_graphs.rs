//! Как считать инструменты и обработку звука: раздел `[sound_graphs]` файла настроек. Своей страницы в окне у него нет:
//! обычных чисел хватает всем, а трогают их, когда видеокарта занята чем-то ещё или хвост нужен длиннее.
//!
//! Умолчания берутся у движка через [`SoundChoices::default`], второй копии здесь нет.
use crate::engine::sound_graphs::SoundChoices;
use serde::{Deserialize, Serialize};
use std::{ops::RangeInclusive, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SoundGraphSettings {
    /// Отсчётов в одном блоке, пока слушают. Меньше — ручка отзывается быстрее, больше — меньше отправок видеокарте.
    pub live_block: u32,
    /// Сколько блоков посчитано вперёд: запас на случай, когда видеокарта занята.
    pub live_blocks_ahead: u32,
    /// Сколько ждать опоздавший блок, в миллисекундах. Дольше — вместо него звучит запасной путь.
    pub patience_ms: u32,
    /// Сколько ждать первый звук после пуска, в миллисекундах.
    pub start_patience_ms: u32,
    /// Сколько прошлого звука вспоминать при пуске с середины, в секундах.
    pub longest_catch_up_seconds: f32,
    /// Отсчётов в одном блоке, когда пишут файл.
    pub file_block: u32,
    /// Тише этого звук считается неслышным, в децибелах: по нему отмеряют хвосты.
    pub quiet_db: f32,
    /// Что слышно, если звук не успел никто.
    pub when_late: WhenLate,
    /// Сколько самое большее звучит хвост за концом клипа, в секундах.
    pub longest_tail_seconds: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhenLate {
    /// Звук плавно стихает и так же возвращается.
    Silence,
    /// Звук без обработки: эффект на миг пропадает, а клип слышен.
    Unprocessed,
}

fn milliseconds(length: Duration) -> u32 {
    u32::try_from(length.as_millis()).unwrap_or(u32::MAX)
}

/// Секунды из файла в пределах `limits`; вместо не-числа — обычные.
fn seconds(typed: f32, usual: Duration, limits: &RangeInclusive<f32>) -> Duration {
    if typed.is_finite() {
        Duration::from_secs_f32(typed.clamp(*limits.start(), *limits.end()))
    } else {
        usual
    }
}

impl SoundGraphSettings {
    /// Дольше пяти минут хвост держал бы видеокарту ради звука, которого никто не ждёт.
    pub const LONGEST_TAILS: RangeInclusive<f32> = 0.0..=300.0;
    /// Предел самого движка: дольше он прошлого не помнит.
    pub const LONGEST_CATCH_UPS: RangeInclusive<f32> = 0.0..=60.0;

    pub fn is_usual(&self) -> bool {
        *self == Self::default()
    }

    /// Настройки в том виде, в каком их ждёт мост к движку. Числа блоков и сроков к пределам прижимает сам движок.
    pub(crate) fn choices(&self) -> SoundChoices {
        let usual = SoundChoices::default();
        SoundChoices {
            live_block: self.live_block,
            live_blocks_ahead: self.live_blocks_ahead,
            patience: Duration::from_millis(self.patience_ms.into()),
            start_patience: Duration::from_millis(self.start_patience_ms.into()),
            longest_catch_up: seconds(
                self.longest_catch_up_seconds,
                usual.longest_catch_up,
                &Self::LONGEST_CATCH_UPS,
            ),
            file_block: self.file_block,
            quiet_db: self.quiet_db,
            late_is_heard: self.when_late == WhenLate::Unprocessed,
            longest_tail: seconds(
                self.longest_tail_seconds,
                usual.longest_tail,
                &Self::LONGEST_TAILS,
            ),
        }
    }
}

impl Default for SoundGraphSettings {
    fn default() -> Self {
        let usual = SoundChoices::default();
        Self {
            live_block: usual.live_block,
            live_blocks_ahead: usual.live_blocks_ahead,
            patience_ms: milliseconds(usual.patience),
            start_patience_ms: milliseconds(usual.start_patience),
            longest_catch_up_seconds: usual.longest_catch_up.as_secs_f32(),
            file_block: usual.file_block,
            quiet_db: usual.quiet_db,
            when_late: if usual.late_is_heard {
                WhenLate::Unprocessed
            } else {
                WhenLate::Silence
            },
            longest_tail_seconds: usual.longest_tail.as_secs_f32(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_engine::audio::{GraphSettings, LatePolicy};

    #[test]
    fn defaults_are_the_engines_own() {
        let choices = SoundGraphSettings::default().choices();
        assert_eq!(choices, SoundChoices::default());
        assert_eq!(choices.graph(), GraphSettings::default());
    }

    #[test]
    fn silly_numbers_are_limited_and_typos_are_told() {
        let text = "live_block = 1\nquiet_db = 40\nlongest_tail_seconds = 1e9\nwhen_late = \"unprocessed\"\n";
        let settings: SoundGraphSettings = toml::from_str(text).unwrap();
        let choices = settings.choices();
        assert_eq!(choices.graph().live.block_frames, 64);
        assert_eq!(choices.graph().quiet_db, -20.0);
        assert_eq!(choices.graph().late, LatePolicy::Unprocessed);
        assert_eq!(choices.longest_tail, Duration::from_secs(300));
        assert!(toml::from_str::<SoundGraphSettings>("live_blok = 3").is_err());
    }
}
