//! Где лежит кеш и сколько ему можно занять: раздел `[storage]` файла настроек.
use serde::{Deserialize, Serialize};
use std::{ops::RangeInclusive, path::PathBuf};

const GIGABYTE: u64 = 1_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageSettings {
    /// Папка кеша. Без ключа — обычное место. Начинает работать с перезапуска.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// Предел на всё вместе, в гигабайтах.
    pub limit_gb: u32,
}

impl StorageSettings {
    pub const LIMITS_GB: RangeInclusive<u32> = 1..=4000;

    /// Предел в байтах. Число за краем из файла встаёт на край.
    pub fn limit(&self) -> u64 {
        let limit = self.limit_gb;
        u64::from(limit.clamp(*Self::LIMITS_GB.start(), *Self::LIMITS_GB.end())) * GIGABYTE
    }
}

impl Default for StorageSettings {
    fn default() -> Self {
        Self {
            folder: None,
            limit_gb: 50,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_read_and_a_silly_limit_is_corrected() {
        let read = |text: &str| toml::from_str::<StorageSettings>(text).unwrap();
        assert_eq!(read(""), StorageSettings::default());
        assert_eq!(read("limit_gb = 0").limit(), GIGABYTE);
        let settings = read("folder = \"/fast/cache\"\nlimit_gb = 200");
        assert_eq!(settings.folder, Some(PathBuf::from("/fast/cache")));
        assert_eq!(settings.limit(), 200 * GIGABYTE);
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(read(&text), settings);
    }
}
