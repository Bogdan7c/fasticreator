//! Работа, которой нет в файле проекта: раздел `[unsaved_work]` файла настроек.
use super::described::described;
use crate::{saving::SafetyCopies, session::project::KeepsDiscarded};
use serde::{Deserialize, Serialize};
use std::{ops::RangeInclusive, time::Duration};

const SECONDS_AN_HOUR: u64 = 60 * 60;
const SECONDS_A_DAY: u64 = 24 * SECONDS_AN_HOUR;

described! {
    /// Что делать с работой, которой нет в файле проекта.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct UnsavedWorkSettings {
        /// Класть ли в личную папку страховочную копию работы, которой нет в её файле. Автосохранение тут ни при чём: в файлы человека копии не пишут, и нужны они как раз
        /// тогда, когда писать в файл нельзя или рано.
        #[setting(owner_only(Why::WritesToDisk).on(SettingsPage::General))]
        pub safety_copies: bool,
        /// Раз в сколько секунд их класть: столько работы самое большее пропадёт при вылете.
        #[setting(owner_only(Why::WritesToDisk).within(Self::EVERY_SECONDS).on(SettingsPage::General))]
        pub every_seconds: u32,
        /// Сколько дней хранить копию работы, которую человек сохранять отказался. О ней не спрашивают, но передумать ещё можно.
        #[setting(owner_only(Why::WritesToDisk).within(Self::DISCARDED_DAYS).on(SettingsPage::General))]
        pub discarded_days: u32,
        /// Сколько ещё часов ждать, когда срок ненужной копии вышел. Часы компьютера могли уйти вперёд, и за это время их успеют вернуть. В окне этого выбора нет: он нужен только тому, у
        /// кого часы врут часто.
        #[setting(owner_only(Why::WritesToDisk).within(Self::OVERDUE_HOURS))]
        pub overdue_hours: u32,
    }
}

impl Default for UnsavedWorkSettings {
    fn default() -> Self {
        Self {
            safety_copies: true,
            every_seconds: 30,
            discarded_days: 30,
            overdue_hours: 24,
        }
    }
}

impl UnsavedWorkSettings {
    /// Чаще большой проект только и писался бы, а реже вылет стоил бы слишком дорого.
    pub const EVERY_SECONDS: RangeInclusive<u32> = 5..=600;
    /// Меньше дня не хватит и на то, чтобы передумать, а десяти лет хватит тому, кто не убирает ничего.
    pub const DISCARDED_DAYS: RangeInclusive<u32> = 1..=3650;

    /// Часа хватает, чтобы заметить перевод часов и закрыть редактор, а дольше месяца ждать незачем.
    pub const OVERDUE_HOURS: RangeInclusive<u32> = 1..=720;

    /// Нелепые числа из файла прижаты к пределам, здесь и ниже.
    pub fn copies(self) -> SafetyCopies {
        SafetyCopies {
            is_on: self.safety_copies,
            every: Duration::from_secs(within(self.every_seconds, &Self::EVERY_SECONDS)),
        }
    }

    pub fn keeps_discarded(self) -> KeepsDiscarded {
        let days = within(self.discarded_days, &Self::DISCARDED_DAYS);
        let hours = within(self.overdue_hours, &Self::OVERDUE_HOURS);
        KeepsDiscarded {
            for_at_least: Duration::from_secs(days * SECONDS_A_DAY),
            then_waits: Duration::from_secs(hours * SECONDS_AN_HOUR),
        }
    }
}

fn within(number: u32, limits: &RangeInclusive<u32>) -> u64 {
    number.clamp(*limits.start(), *limits.end()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silly_numbers_are_held_to_the_limits() {
        let silly = UnsavedWorkSettings {
            every_seconds: 0,
            discarded_days: 0,
            overdue_hours: 0,
            ..Default::default()
        };
        assert_eq!(silly.copies().every, Duration::from_secs(5));
        let keeps = silly.keeps_discarded();
        assert_eq!(keeps.for_at_least, Duration::from_secs(86_400));
        assert_eq!(keeps.then_waits, Duration::from_secs(3600));
        let usual = UnsavedWorkSettings::default().copies();
        assert!(usual.is_on);
        assert_eq!(usual.every, Duration::from_secs(30));
    }
}
