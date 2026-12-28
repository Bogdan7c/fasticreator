//! Проект, прочитанный из файла: документ и всё, что файл рассказал о нём.
use super::{
    copies::KeptCopy,
    home::{At, Lives, Look},
};
use crate::{
    editor::DocumentOrigin,
    model::{identity::ProjectIdentity, ids::MediaId, window_view::WindowView},
    project_file::{LoadError, OwnFile},
};
use kernel::{Opened, Whole};
use protocol::VariantId;
use std::{path::PathBuf, sync::Arc, time::SystemTime};

#[derive(Debug)]
pub struct ProjectFile {
    /// Имя, которое назвал человек: возможно, ссылка.
    pub path: PathBuf,
    /// Сам файл: где он на самом деле и можно ли в него писать.
    pub place: Arc<OwnFile>,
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
    /// `now_open` — файл, который программа держит сейчас. Открывают проекты через [`ProjectHome::read`](super::ProjectHome::read):
    /// он это знает.
    pub(super) fn read(path: PathBuf, now_open: Option<&OwnFile>) -> Result<Self, LoadError> {
        let (loaded, place) = OwnFile::read(&path, now_open)?;
        Ok(Self {
            path,
            place: Arc::new(place),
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

    /// Документ — сессии, а место файла и взгляд — программе. Копия спасённой работы проекту не место: своего файла у неё ещё нет.
    pub fn split(self) -> (Opened, At) {
        let (origin, lives) = match KeptCopy::at(&self.path, &self.place) {
            Some(copy) => (DocumentOrigin::Rescued, Lives::InCopy(copy)),
            None => {
                let origin = DocumentOrigin::File {
                    written_at: self.written_at,
                    identity: self.identity,
                };
                let (path, file) = (self.path, self.place);
                (origin, Lives::InFile { path, file })
            }
        };
        let look = Look {
            window: self.view,
            variant: VariantId(self.document.variants.shown),
        };
        let opened = Opened {
            document: self.document.document,
            origin,
            variants: self.document.variants,
        };
        (opened, At { lives, look })
    }
}
