//! Проект, прочитанный из файла: документ и всё, что файл рассказал о нём.
use crate::{
    editor::DocumentOrigin,
    model::{identity::ProjectIdentity, ids::MediaId, window_view::WindowView},
    project_file::{LoadError, load_document},
};
use kernel::{Opened, Whole};
use std::{path::PathBuf, time::SystemTime};

#[derive(Debug)]
pub struct ProjectFile {
    pub path: PathBuf,
    /// Проект вместе с рабочими ветками.
    pub document: Whole,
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
            document: Whole {
                document: loaded.document,
                variants: loaded.variants,
            },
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
            document: self.document.document,
            origin,
            variants: self.document.variants,
        };
        (opened, (self.path, self.view))
    }
}
