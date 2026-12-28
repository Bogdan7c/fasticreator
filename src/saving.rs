//! Что бывает с файлом проекта: просьбы, которые ждут ответа о несохранённом, и чем кончились запись и чтение.
//!
//! Ведёт сохранение приложение, а объясняет его тот, кто показывает. Здесь только их общий язык.
use crate::{
    model::identity::ProjectIdentity,
    model::{ids::MediaId, project::Project, window_view::WindowView},
    project_file::{LoadError, OwnFile, WriteError},
};
use kernel::MayLose;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime},
};

/// Сохраняет ли программа сама и как часто, пока есть что сохранять. Выбирает человек, хранят настройки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Autosaving {
    pub is_on: bool,
    pub every: Duration,
}

// Отложенное действие: New, Open или закрытие окна ждут ответа про несохранённые правки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingIntent {
    // Создать новый проект.
    NewProject,
    // Открыть проект из файла.
    OpenProject,
    // Закрыть окно приложения.
    CloseWindow,
}

/// Что делать с проектом, которого в его файл не записать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChoice {
    /// Записать под другим именем.
    SaveAs,
    /// Записать поверх чужой записи — той, о которой сказали.
    Replace,
    /// Взять то, что лежит в файле, а своё оставить.
    OpenTheirs,
    /// Решить потом.
    Later,
}

// Ответ пользователя на вопрос о несохранённых изменениях.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedChoice {
    // Сначала записать документ, потом выполнить действие.
    Save,
    // Выполнить действие, потеряв правки.
    Discard,
    // Отказаться от действия.
    Cancel,
}

// Почему началась запись: от этого зависит, показывать ли подтверждение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveReason {
    // Пользователь попросил сохранить.
    User,
    // Сработало автоматическое сохранение.
    Autosave,
}

// Что произошло при работе с файлом проекта.
// Тексты для пользователя живут в слое интерфейса: этот модуль слов не знает.
pub enum SaveEvent {
    // Документ записан в файл.
    Saved {
        // Путь файла проекта: из него выводится имя проекта в шапке окна.
        path: PathBuf,
        // Причина записи: автосохранение подтверждается словами только при отказе.
        reason: SaveReason,
    },
    // Запись файла не удалась: прежний файл проекта остался целым.
    WriteFailed {
        // Путь, по которому пытались записать файл.
        path: PathBuf,
        // Причина отказа.
        error: WriteError,
    },
    // Запись уже идёт: второй раз тот же документ не пишется.
    AlreadySaving,
    // Документ совпадает с файлом: писать нечего.
    NothingToSave,
    // Начать запись прямо сейчас нельзя.
    SaveUnavailable,
    // Проект прочитан из файла: приложение заменяет документ целиком.
    ProjectOpened {
        /// Личность, записанная в файле.
        identity: Option<ProjectIdentity>,
        /// Как на проект смотрели, когда его записывали.
        view: WindowView,
        // Путь файла проекта.
        path: PathBuf,
        /// Сам файл и замок на нём.
        place: Arc<OwnFile>,
        // Прочитанный документ: он уже проверен целиком.
        document: Box<Project>,
        // Время последней записи файла, если оно известно.
        written_at: Option<SystemTime>,
        // Источники, файлы которых недоступны: из документа они не выбрасываются.
        unresolved: Vec<MediaId>,
        /// Что из нынешнего проекта можно потерять.
        may_lose: MayLose,
    },
    // Прочитать файл не удалось: документ приложения остался прежним.
    OpenFailed {
        // Путь, по которому читали файл.
        path: PathBuf,
        // Причина отказа.
        error: LoadError,
    },
    // Создан новый пустой проект: приложение заменяет документ целиком.
    ProjectCreated {
        // Новый документ с настройками по умолчанию.
        document: Box<Project>,
        may_lose: MayLose,
    },
}
