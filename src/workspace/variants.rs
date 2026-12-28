//! Панель сравнения веток: раздел `[variants]` файла настроек. Своей страницы в окне у него нет.
use crate::preferences::described::described;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct VariantSettings {
        /// Сколько перемен одного объекта видно сразу в сравнении веток: остальные — за строкой «+ N more».
        #[setting(choice().within(Self::SHOWN))]
        pub changes_shown: u32,
        /// Сколько объектов видно сразу в сравнении веток.
        #[setting(choice().within(Self::SHOWN))]
        pub objects_shown: u32,
    }
}

impl Default for VariantSettings {
    fn default() -> Self {
        Self {
            // Больше четырёх строк об одном клипе закрывают от глаз соседние.
            changes_shown: 4,
            objects_shown: 40,
        }
    }
}

impl VariantSettings {
    /// Ноль спрятал бы всё, а без верхнего предела список в тысячи строк рисовался бы целиком.
    const SHOWN: RangeInclusive<u32> = 1..=1000;

    pub fn changes(self) -> usize {
        Self::limited(self.changes_shown)
    }

    pub fn objects(self) -> usize {
        Self::limited(self.objects_shown)
    }

    fn limited(count: u32) -> usize {
        count.clamp(*Self::SHOWN.start(), *Self::SHOWN.end()) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silly_numbers_are_limited_and_unknown_names_refused() {
        let read = |text| toml::from_str::<VariantSettings>(text);
        let settings = read("changes_shown = 0\nobjects_shown = 4000000000").unwrap();
        assert_eq!((settings.changes(), settings.objects()), (1, 1000));
        assert_eq!(read("").unwrap(), VariantSettings::default());
        assert!(read("shown = 3").is_err());
    }
}
