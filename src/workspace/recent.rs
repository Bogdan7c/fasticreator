//! Недавние проекты: раздел `[recent]` файла настроек.
use crate::preferences::described::described;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Больше этого список перестаёт читаться меню: выбрать в нём труднее, чем открыть файл.
const MOST_REMEMBERED: usize = 30;

described! {
    /// Сколько проектов помнит меню File. Сами они — память окна: [`RecentFiles`].
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct RecentSettings {
        /// Сколько недавних проектов предлагать. Ноль — не помнить.
        #[setting(choice().within(0..=MOST_REMEMBERED))]
        pub keep: usize,
    }
}

described! {
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct RecentFiles {
        /// Недавние проекты, самый новый первым.
        #[setting(window())]
        pub files: Vec<PathBuf>,
    }
}

impl Default for RecentSettings {
    fn default() -> Self {
        Self { keep: 10 }
    }
}

impl RecentSettings {
    /// Слишком большое число из файла прижато к пределу.
    fn most(self) -> usize {
        self.keep.min(MOST_REMEMBERED)
    }
}

impl RecentFiles {
    /// Список не длиннее, чем просили помнить.
    pub fn listed(&self, wanted: RecentSettings) -> &[PathBuf] {
        &self.files[..self.files.len().min(wanted.most())]
    }

    /// Ставит проект первым. `true` — список изменился.
    ///
    /// Путь не из букв в файл настроек не записать: с ним не сохранились бы и остальные настройки,
    /// поэтому такой проект не запоминается.
    pub fn note(&mut self, path: &Path, wanted: RecentSettings) -> bool {
        if path.to_str().is_none() {
            return false;
        }
        let before = self.files.clone();
        self.files.retain(|known| known != path);
        self.files.insert(0, path.to_owned());
        self.files.truncate(wanted.most());
        self.files != before
    }

    pub fn clear(&mut self) {
        self.files.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(recent: &RecentFiles, wanted: RecentSettings) -> Vec<&str> {
        let listed = recent.listed(wanted).iter();
        listed.filter_map(|it| it.to_str()).collect()
    }

    #[test]
    fn the_newest_project_is_first_and_the_list_keeps_its_length() {
        let mut recent = RecentFiles::default();
        let two = RecentSettings { keep: 2 };
        for name in ["a", "b", "a", "c"] {
            recent.note(Path::new(name), two);
        }
        assert_eq!(names(&recent, two), ["c", "a"]);
        assert!(!recent.note(Path::new("c"), two), "уже первый");
        assert!(names(&recent, RecentSettings { keep: 0 }).is_empty());
    }

    #[test]
    fn a_silly_length_from_the_file_is_clamped() {
        let mut recent = RecentFiles::default();
        let silly = RecentSettings { keep: 10_000 };
        for number in 0..100 {
            recent.note(Path::new(&number.to_string()), silly);
        }
        assert_eq!(recent.listed(silly).len(), MOST_REMEMBERED);
    }
}
