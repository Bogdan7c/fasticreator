//! С чего начинает редактор. Ключи запуска и размер окна разбирает оболочка.
use crate::model::fixtures::FixtureId;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartRequest {
    /// Набор данных для разработки. `None` — пустой проект.
    pub fixture: Option<FixtureId>,
    /// Файл настроек рабочего пространства. `None` — системный: проверки называют свой, чтобы не трогать
    /// настройки человека.
    pub workspace_path: Option<PathBuf>,
    /// Проект, который открывается сразу.
    pub project_path: Option<PathBuf>,
}
