//! Запись голоса: раздел `[voice]` файла настроек.
use super::described::described;
use media_engine::recording::RecordingRules;
use serde::{Deserialize, Serialize};
use std::{ops::RangeInclusive, time::Duration};

described! {
    /// Как записывают голос.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct VoiceSettings {
        /// Сколько секунд отсчитывать перед записью голоса. 0 — начинать сразу, как только включится микрофон. Программам закрыто: отсчёт и есть время, за которое человек успевает
        /// оборвать запись, начатую не им.
        #[setting(owner_only(Why::OpensAccess).within(Self::COUNTDOWN_SECONDS).on(SettingsPage::General))]
        pub countdown_seconds: u32,
        /// Сколько секунд сказанного держать в памяти, пока диск не отвечает. Не поместится — пропадёт, и редактор скажет сколько. Минута занимает 11 мегабайт, и только пока диск молчит.
        #[setting(choice().within(Self::STOCK_SECONDS))]
        pub stock_seconds: u32,
        /// Раз в сколько секунд класть записанное на сам накопитель: столько самое большее пропадёт, если погаснет свет.
        #[setting(choice().within(Self::CONFIRM_SECONDS))]
        pub confirm_seconds: u32,
    }
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            countdown_seconds: 3,
            stock_seconds: 120,
            confirm_seconds: 3,
        }
    }
}

impl VoiceSettings {
    pub const COUNTDOWN_SECONDS: RangeInclusive<u32> = 0..=10;
    /// Меньше десяти секунд диск молчит и просто от занятости, а полчаса речи — это треть гигабайта памяти.
    const STOCK_SECONDS: RangeInclusive<u32> = 10..=1800;
    /// Чаще секунды накопитель не успевал бы ничего другого.
    const CONFIRM_SECONDS: RangeInclusive<u32> = 1..=60;

    /// Сколько отсчитывать. Нелепые числа из файла прижаты к пределам, здесь и ниже.
    pub fn countdown(self) -> Duration {
        within(self.countdown_seconds, &Self::COUNTDOWN_SECONDS)
    }

    pub fn rules(self) -> RecordingRules {
        RecordingRules {
            stock: within(self.stock_seconds, &Self::STOCK_SECONDS),
            confirm_every: within(self.confirm_seconds, &Self::CONFIRM_SECONDS),
        }
    }
}

fn within(seconds: u32, limits: &RangeInclusive<u32>) -> Duration {
    Duration::from_secs(seconds.clamp(*limits.start(), *limits.end()).into())
}
