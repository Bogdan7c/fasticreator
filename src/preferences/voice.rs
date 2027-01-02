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
        /// Сколько секунд ждать, пока на экране покажется, что микрофон включает программа. Не показалось — окна не видно, и микрофон остаётся выключен. Записи, начатой рукой, это не касается.
        #[setting(choice().within(Self::SEEN_SECONDS))]
        pub seen_within_seconds: u32,
        /// Сколько секунд ждать, пока ответит диск, на который пишут голос. Дольше — запись продолжается в папке спасённых записей, на диске с личными файлами программы.
        #[setting(choice().within(Self::DISK_SECONDS))]
        pub disk_answers_within_seconds: u32,
        /// Сколько секунд ждать, пока откроется микрофон. Не открылся — записи не будет, и редактор об этом скажет.
        #[setting(choice().within(Self::MICROPHONE_SECONDS))]
        pub microphone_answers_within_seconds: u32,
    }
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            countdown_seconds: 3,
            stock_seconds: 120,
            confirm_seconds: 3,
            seen_within_seconds: 2,
            disk_answers_within_seconds: 10,
            microphone_answers_within_seconds: 10,
        }
    }
}

impl VoiceSettings {
    pub const COUNTDOWN_SECONDS: RangeInclusive<u32> = 0..=10;
    /// Меньше десяти секунд диск молчит и просто от занятости, а полчаса речи — это треть гигабайта памяти.
    const STOCK_SECONDS: RangeInclusive<u32> = 10..=1800;
    /// Чаще секунды накопитель не успевал бы ничего другого.
    const CONFIRM_SECONDS: RangeInclusive<u32> = 1..=60;

    /// Меньше секунды не хватит занятой машине, а дольше полуминуты программа принимает за зависшее окно.
    const SEEN_SECONDS: RangeInclusive<u32> = 1..=30;

    /// Уснувший внешний диск раскручивается и по пять секунд: быстрее двух здоровый принимали бы за мёртвый.
    const DISK_SECONDS: RangeInclusive<u32> = 2..=120;

    /// Беспроводной микрофон включается и по нескольку секунд.
    const MICROPHONE_SECONDS: RangeInclusive<u32> = 2..=120;

    pub fn seen_within(self) -> Duration {
        within(self.seen_within_seconds, &Self::SEEN_SECONDS)
    }

    /// Сколько отсчитывать. Нелепые числа из файла прижаты к пределам, здесь и ниже.
    pub fn countdown(self) -> Duration {
        within(self.countdown_seconds, &Self::COUNTDOWN_SECONDS)
    }

    pub fn rules(self) -> RecordingRules {
        RecordingRules {
            stock: within(self.stock_seconds, &Self::STOCK_SECONDS),
            confirm_every: within(self.confirm_seconds, &Self::CONFIRM_SECONDS),
            lead_in: self.countdown(),
            disk_answers_within: within(self.disk_answers_within_seconds, &Self::DISK_SECONDS),
            device_answers_within: within(
                self.microphone_answers_within_seconds,
                &Self::MICROPHONE_SECONDS,
            ),
        }
    }
}

fn within(seconds: u32, limits: &RangeInclusive<u32>) -> Duration {
    Duration::from_secs(seconds.clamp(*limits.start(), *limits.end()).into())
}
