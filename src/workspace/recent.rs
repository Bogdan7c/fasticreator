//! Недавние проекты: раздел `[recent]` файла настроек.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Больше этого список перестаёт читаться меню: выбрать в нём труднее, чем открыть файл.
const MOST_REMEMBERED: usize = 30;

/// Что меню File помнит об открытых проектах.
///
/// ```toml
/// [recent]
/// keep = 10        # сколько помнить, от 0 (не помнить) до 30
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RecentProjects {
    pub keep: usize,
    /// Самый новый первым.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<PathBuf>,
}

impl Default for RecentProjects {
    fn default() -> Self {
        Self {
            keep: 10,
            files: Vec::new(),
        }
    }
}

impl RecentProjects {
    /// Сколько помнить: слишком большое число из файла прижато к пределу.
    fn keep(&self) -> usize {
        self.keep.min(MOST_REMEMBERED)
    }

    /// Список не длиннее, чем просили помнить.
    pub fn listed(&self) -> &[PathBuf] {
        &self.files[..self.files.len().min(self.keep())]
    }

    /// Ставит проект первым. `true` — список изменился.
    ///
    /// Путь не из букв в файл настроек не записать: с ним не сохранились бы и остальные настройки,
    /// поэтому такой проект не запоминается.
    pub fn note(&mut self, path: &Path) -> bool {
        if path.to_str().is_none() {
            return false;
        }
        let before = self.files.clone();
        self.files.retain(|known| known != path);
        self.files.insert(0, path.to_owned());
        self.files.truncate(self.keep());
        self.files != before
    }

    pub fn clear(&mut self) {
        self.files.clear();
    }

    pub(super) fn is_usual(&self) -> bool {
        *self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(recent: &RecentProjects) -> Vec<&str> {
        recent
            .listed()
            .iter()
            .filter_map(|it| it.to_str())
            .collect()
    }

    #[test]
    fn the_newest_project_is_first_and_the_list_keeps_its_length() {
        let mut recent = RecentProjects {
            keep: 2,
            ..Default::default()
        };
        for name in ["a", "b", "a", "c"] {
            recent.note(Path::new(name));
        }
        assert_eq!(names(&recent), ["c", "a"]);
        assert!(!recent.note(Path::new("c")), "уже первый");
        recent.keep = 0;
        assert!(names(&recent).is_empty());
    }

    #[test]
    fn a_silly_length_from_the_file_is_clamped() {
        let mut recent = RecentProjects {
            keep: 10_000,
            ..Default::default()
        };
        for number in 0..100 {
            recent.note(Path::new(&number.to_string()));
        }
        assert_eq!(recent.listed().len(), MOST_REMEMBERED);
    }
}
