//! Общий язык стола и окна: о чём спрашивают человека, что он отвечает и чем кончилась работа с файлом. Слов здесь нет: их подбирает окно.
use super::super::{Leaving, NotKept, NotSafe, ProjectFile};
use crate::{
    model::project::Project,
    project_file::{LoadError, WriteError},
    saving::SaveReason,
};
use std::path::{Path, PathBuf};

/// Действие, которое ждёт ответа о несохранённых правках.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingIntent {
    NewProject,
    OpenProject,
    CloseWindow,
}

/// Что делать с проектом, которого в его файл не записать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChoice {
    /// Записать под другим именем.
    SaveAs,
    /// Записать поверх чужой записи — той, о которой сказали.
    Replace,
    /// Взять то, что лежит в файле, а своё оставить копией в стороне.
    OpenTheirs,
    /// Решить потом.
    Later,
}

/// Ответ на вопрос о несохранённых правках.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedChoice {
    /// Сначала записать, потом сделать то, о чём просили.
    Save,
    /// Сделать, потеряв правки.
    Discard,
    /// Не делать ничего.
    Cancel,
}

/// Что произошло с файлом проекта.
pub enum SaveEvent {
    Saved {
        /// Из пути выводится имя проекта в шапке окна.
        path: PathBuf,
        reason: SaveReason,
    },
    /// Файл не записан, и прежний цел.
    WriteFailed { path: PathBuf, error: WriteError },
    /// Документ совпадает с файлом: писать нечего.
    NothingToSave,
    /// Начать запись прямо сейчас нельзя.
    SaveUnavailable,
    /// Сохранять это окно больше не может.
    SavingStopped,
    /// Диск под файлом молчит. `kept` — где работа лежит тем временем.
    DiskIsSilent {
        path: PathBuf,
        kept: Result<PathBuf, NotSafe>,
    },
    /// То же, а окно хотели закрыть. Ждать диска его больше не держат, и решает человек.
    DiskHoldsTheWindow {
        path: PathBuf,
        kept: Result<PathBuf, NotSafe>,
    },
    /// Проект прочитан и проверен: пора сменить на него открытый.
    ProjectOpened {
        file: Box<ProjectFile>,
        /// С каким проектом и с какой его работой согласились расстаться и отложена ли она копией.
        leaving: Leaving,
    },
    /// Своя версия лежит в стороне, а открыт уже другой проект.
    VersionKept { copy: PathBuf },
    /// Свою версию отложили, а расставаться с ней не пришлось: она открыта по-прежнему. Копия полежит, пока работу не сохранят.
    CopyStays { copy: PathBuf },
    /// Своей версии места в стороне не нашлось, поэтому открыта по-прежнему она.
    VersionNotKept { why: NotKept },
    /// Своя версия лежала в стороне, но, пока проект меняли, её не стало, и положить её снова не вышло.
    VersionIsLost { why: NotKept },
    /// Работы нет в файле, и страховочную копию её положить некуда.
    NoSafetyCopy { why: NotSafe },
    /// Файл не прочитан: открыт прежний проект.
    OpenFailed {
        path: PathBuf,
        error: LoadError,
        /// Копия прежнего, которую успели отложить: судьба у неё та же, что у [`Self::CopyStays`].
        kept: Option<PathBuf>,
    },
    /// Пустой проект готов: пора сменить на него открытый.
    ProjectCreated {
        document: Box<Project>,
        leaving: Leaving,
    },
}

impl SaveEvent {
    /// Копия, о которой надо сказать, когда проект и правда сменится.
    pub fn kept_copy(&self) -> Option<&Path> {
        match self {
            Self::ProjectOpened { leaving, .. } | Self::ProjectCreated { leaving, .. } => {
                leaving.kept_copy()
            }
            _ => None,
        }
    }
}
