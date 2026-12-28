//! Проект, прочитанный из файла: документ и всё, что файл рассказал о нём.
use crate::{
    editor::DocumentOrigin,
    model::{identity::ProjectIdentity, ids::MediaId, project::Project, window_view::WindowView},
    project_file::{LoadError, load_document},
};
use kernel::Opened;
use std::{path::PathBuf, time::SystemTime};

#[derive(Debug)]
pub struct ProjectFile {
    pub path: PathBuf,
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
    pub fn read(path: PathBuf) -> Result<Self, LoadError> {
        let loaded = load_document(&path)?;
        Ok(Self {
            path,
            document: loaded.document,
            identity: loaded.identity,
            view: loaded.view,
            written_at: loaded.written_at,
            unresolved: loaded.unresolved_sources,
        })
    }

    /// Документ — сессии, а место файла и взгляд — программе.
    pub fn split(self) -> (Opened, (PathBuf, WindowView)) {
        let origin = DocumentOrigin::File {
            written_at: self.written_at,
            identity: self.identity,
        };
        let opened = Opened {
            document: self.document,
            origin,
        };
        (opened, (self.path, self.view))
    }
}
