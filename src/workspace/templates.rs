//! Где лежат шаблоны и какими они бывают: раздел `[templates]` файла настроек. Своих полей в окне у него нет:
//! папку открывает кнопка над плитками, а менять её приходится тем, у кого шаблоны общие на несколько
//! компьютеров.
use crate::preferences::described::described;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

described! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct TemplateSettings {
        /// Папка с шаблонами, например общая на сетевом диске. Пусто — своя папка программы. Действует после
        /// перезапуска.
        #[setting(place(PlaceUse::Writes).after_restart())]
        pub folder: Option<PathBuf>,
        /// Больше мегабайт картинок, видео и шрифтов шаблон не несёт, и чужой такой не открывается.
        #[setting(choice().within(Self::MEGABYTES).after_restart())]
        pub most_megabytes: u64,
    }
}

impl Default for TemplateSettings {
    fn default() -> Self {
        Self {
            folder: None,
            most_megabytes: 500,
        }
    }
}

impl TemplateSettings {
    /// Меньше мегабайта не займёт и одна фотография, а сотни гигабайт заняли бы диск.
    const MEGABYTES: std::ops::RangeInclusive<u64> = 1..=100_000;

    /// Нелепое число из файла прижато.
    pub fn most_bytes(&self) -> u64 {
        self.most_megabytes
            .clamp(*Self::MEGABYTES.start(), *Self::MEGABYTES.end())
            << 20
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silly_size_is_clamped() {
        for (megabytes, limit) in [(0, 1), (500, 500), (u64::MAX, 100_000)] {
            let settings = TemplateSettings {
                most_megabytes: megabytes,
                ..TemplateSettings::default()
            };
            assert_eq!(settings.most_bytes(), limit << 20);
        }
    }
}
