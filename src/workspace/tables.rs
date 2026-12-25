//! Как ввозить таблицы: раздел `[tables]` файла настроек. Своих полей в окне у него нет: обновление
//! включают у каждой таблицы отдельно.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableSettings {
    /// Обновлять ли новую таблицу, когда её файл меняется.
    pub follows_file: bool,
}

impl Default for TableSettings {
    fn default() -> Self {
        Self { follows_file: true }
    }
}

impl TableSettings {
    pub(super) fn is_usual(&self) -> bool {
        *self == Self::default()
    }
}
