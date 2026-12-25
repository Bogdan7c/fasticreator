//! Где лежат шаблоны и какими они бывают: раздел `[templates]` файла настроек. Своих полей в окне у него нет:
//! папку открывает кнопка над плитками, а менять её приходится тем, у кого шаблоны общие на несколько
//! компьютеров.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TemplateSettings {
    /// Папка с шаблонами, например общая на сетевом диске. Пусто — своя папка программы. Действует после
    /// перезапуска.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// Больше мегабайт картинок, видео и шрифтов шаблон не несёт, и чужой такой не открывается.
    pub most_megabytes: u64,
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
    /// Нелепое число из файла прижато: меньше мегабайта не займёт и одна фотография, а сотни гигабайт
    /// заняли бы диск.
    pub fn most_bytes(&self) -> u64 {
        const LIMITS: std::ops::RangeInclusive<u64> = 1..=100_000;
        self.most_megabytes.clamp(*LIMITS.start(), *LIMITS.end()) << 20
    }

    pub(super) fn is_usual(&self) -> bool {
        *self == Self::default()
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
