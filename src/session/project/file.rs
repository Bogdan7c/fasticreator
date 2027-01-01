//! Проект, прочитанный из файла: документ и всё, что файл рассказал о нём.
use super::{
    copies::KeptCopy,
    home::{At, Lives, Look},
    names::Wanted,
};
use crate::{
    editor::DocumentOrigin,
    model::{identity::ProjectIdentity, ids::ClipId, window_view::WindowView},
    project_file::{LoadError, Locks, LostFile, OwnFile},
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
    /// Это спасённая работа, а не дом проекта: своего файла у неё ещё нет. `None` — обычный проект.
    pub copy: Option<KeptCopy>,
    /// Проект вместе с рабочими ветками.
    pub document: Whole,
    /// `None` — файл записан раньше, чем личности появились.
    pub identity: Option<ProjectIdentity>,
    /// Как на проект смотрели, когда его записывали.
    pub view: WindowView,
    pub written_at: Option<SystemTime>,
    /// Источники, файлы которых недоступны.
    pub lost: Vec<LostFile>,
    /// Клипы, которые в файле держались друг за друга по кругу: их пришлось отпустить.
    pub untied: Vec<ClipId>,
    /// Прежние файлы проекта, рядом с которыми осталась его посчитанная физика.
    pub physics_left_at: Vec<PathBuf>,
}

impl ProjectFile {
    /// `locks` — файлы, которые программа держит сейчас. Открывают проекты через [`ProjectHome::read`](super::ProjectHome::read): он это знает.
    ///
    /// Всё, что нужно от диска, узнают здесь: дальше проект попадёт в поток окна.
    pub(super) fn read(wanted: Wanted, locks: &Locks) -> Result<Self, LoadError> {
        let Wanted { path, seen } = wanted;
        let (loaded, place) = OwnFile::read(&path, locks)?;
        if seen.is_some_and(|seen| place.left() != Some(seen)) {
            return Err(LoadError::NotTheChosen { path });
        }
        let place = Arc::new(place);
        Ok(Self {
            copy: KeptCopy::at(&path, &place),
            path,
            place,
            document: Whole {
                document: loaded.document,
                variants: loaded.variants,
            },
            identity: loaded.identity,
            view: loaded.view,
            written_at: loaded.written_at,
            lost: loaded.lost_files,
            untied: loaded.untied,
            physics_left_at: loaded.physics_left_at,
        })
    }

    /// Документ — сессии, а место файла и взгляд — программе. Копия спасённой работы проекту не место.
    pub fn split(self) -> (Opened, At) {
        let (origin, lives) = match self.copy {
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
        // Копия спасённой работы — не файл проекта: на неё никто не ссылается.
        let in_file = matches!(lives, Lives::InFile { .. }).then(|| self.document.clone());
        let opened = Opened {
            document: self.document.document,
            origin,
            variants: self.document.variants,
        };
        let at = At {
            lives,
            look,
            in_file,
            physics_left_at: self.physics_left_at,
        };
        (opened, at)
    }
}
