//! Проект, прочитанный из файла: документ и всё, что файл рассказал о нём.
use super::home::At;
use crate::{
    editor::DocumentOrigin,
    model::{identity::ProjectIdentity, ids::MediaId, project::Project, window_view::WindowView},
    project_file::{LoadError, OwnFile},
};
use kernel::Opened;
use std::{path::PathBuf, sync::Arc, time::SystemTime};

#[derive(Debug)]
pub struct ProjectFile {
    /// Имя, которое назвал человек: возможно, ссылка.
    pub path: PathBuf,
    /// Сам файл: где он на самом деле и можно ли в него писать.
    pub place: Arc<OwnFile>,
    pub document: Project,
    /// `None` — файл записан раньше, чем личности появились.
    pub identity: Option<ProjectIdentity>,
    /// Как на проект смотрели, когда его записывали.
    pub view: WindowView,
    pub written_at: Option<SystemTime>,
    /// Источники, файлы которых недоступны.
    pub unresolved: Vec<MediaId>,
}

impl ProjectFile {
    /// `now_open` — файл, который программа держит сейчас. Открывают проекты через [`ProjectHome::read`](super::ProjectHome::read):
    /// он это знает.
    pub(super) fn read(path: PathBuf, now_open: Option<&OwnFile>) -> Result<Self, LoadError> {
        let (loaded, place) = OwnFile::read(&path, now_open)?;
        Ok(Self {
            path,
            place: Arc::new(place),
            document: loaded.document,
            identity: loaded.identity,
            view: loaded.view,
            written_at: loaded.written_at,
            unresolved: loaded.unresolved_sources,
        })
    }

    /// Документ — сессии, а место файла и взгляд — программе.
    pub fn split(self) -> (Opened, At) {
        let origin = DocumentOrigin::File {
            written_at: self.written_at,
            identity: self.identity,
        };
        let opened = Opened {
            document: self.document,
            origin,
        };
        let at = At {
            path: self.path,
            file: self.place,
            view: self.view,
        };
        (opened, at)
    }
}
