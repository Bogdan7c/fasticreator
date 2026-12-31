//! Где лежит кеш и сколько ему можно занять: раздел `[storage]` файла настроек.
use crate::preferences::described::described;
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsStr,
    ops::RangeInclusive,
    path::{Path, PathBuf},
    time::Duration,
};

const GIGABYTE: u64 = 1_000_000_000;
/// Папка кеша внутри выбранной: рядом с чужими файлами свои не рассыпаем.
const CORNER: &str = "fasticreator-cache";
/// Папка с тем же смыслом от прежнего имени программы: вкладывать в неё ещё одну незачем.
const FORMER_CORNER: &str = "fasticut-cache";

/// Где в выбранной папке будет лежать кеш.
pub fn corner_in(chosen: &Path) -> PathBuf {
    let is_ours = |name: &OsStr| name == CORNER || name == FORMER_CORNER;
    if chosen.file_name().is_some_and(is_ours) {
        chosen.to_owned()
    } else {
        chosen.join(CORNER)
    }
}

/// То же, но место уже есть на диске: папка, где его не завести, кешу не годится.
pub fn make_corner_in(chosen: &Path) -> std::io::Result<PathBuf> {
    let corner = corner_in(chosen);
    std::fs::create_dir_all(&corner)?;
    Ok(corner)
}

described! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct StorageSettings {
        /// Папка кеша. Без ключа — обычное место. Начинает работать с перезапуска.
        #[setting(place(PlaceUse::Writes).after_restart().on(SettingsPage::Storage))]
        pub folder: Option<PathBuf>,
        /// Предел на всё вместе, в гигабайтах. Лишнее программа стирает с диска сама.
        #[setting(owner_only(Why::WritesToDisk).within(Self::LIMITS_GB).on(SettingsPage::Storage))]
        pub limit_gb: u32,
        /// Сколько хранить кадры, которые больше не подходят монтажу: отменённая правка снова найдёт
        /// их готовыми.
        #[setting(owner_only(Why::WritesToDisk).on(SettingsPage::Storage))]
        pub keep_outdated: KeepFor,
        /// Сколько хранить то, чем не пользуются ни в одном проекте.
        #[setting(owner_only(Why::WritesToDisk).on(SettingsPage::Storage))]
        pub keep_unused: KeepFor,
    }
}

/// Срок хранения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepFor {
    TenMinutes,
    Day,
    Week,
    Month,
    ThreeMonths,
    /// Пока есть место.
    Always,
}

impl KeepFor {
    /// `None` — срока нет.
    pub const fn period(self) -> Option<Duration> {
        const MINUTE: u64 = 60;
        const DAY: u64 = 24 * 60 * MINUTE;
        let seconds = match self {
            Self::TenMinutes => 10 * MINUTE,
            Self::Day => DAY,
            Self::Week => 7 * DAY,
            Self::Month => 30 * DAY,
            Self::ThreeMonths => 90 * DAY,
            Self::Always => return None,
        };
        Some(Duration::from_secs(seconds))
    }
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
            keep_outdated: KeepFor::Day,
            keep_unused: KeepFor::ThreeMonths,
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
