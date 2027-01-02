//! Проект, прочитанный из файла: документ и всё, что файл рассказал о нём.
use super::{
    copies::{BesideItsFile, KeptCopy},
    home::{At, Lives, Look},
    in_time::within,
    names::Wanted,
};
use crate::{
    editor::DocumentOrigin,
    model::{identity::ProjectIdentity, ids::ClipId, window_view::WindowView},
    project_file::{LoadError, Locks, LostFile, OwnFile, WorkMark, WorkMarks},
};
use kernel::{Opened, Whole};
use protocol::VariantId;
use std::{
    io::ErrorKind,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime},
};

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
    /// Какая работа там лежала, когда эту копию выбрали: открыть обещали именно её.
    pub seen: Option<WorkMark>,
    /// Какая работа в нём лежит.
    pub marks: WorkMarks,
    /// Какой спасённая работа приходится той, что лежит в файле, где она жила. Не новее или неизвестно — предлагать этот файл под сохранение нельзя.
    pub beside_its_file: BesideItsFile,
    /// Клипы, которые в файле держались друг за друга по кругу: их пришлось отпустить.
    pub untied: Vec<ClipId>,
    /// Прежние файлы проекта, рядом с которыми осталась его посчитанная физика.
    pub physics_left_at: Vec<PathBuf>,
}

/// Сколько ждать файла, где спасённая работа жила. Не настройка: спрашивают одно время записи, а диск под ним, может быть, и завис, и открыть копию это
/// не мешает.
const FORMER_ANSWERS_WITHIN: Duration = Duration::from_millis(500);

impl ProjectFile {
    /// `locks` — файлы, которые программа держит сейчас. Открывают проекты через [`ProjectHome::read`](super::ProjectHome::read): он это знает.
    ///
    /// Всё, что нужно от диска, узнают здесь: дальше проект попадёт в поток окна.
    pub(super) fn read(wanted: Wanted, locks: &Locks) -> Result<Self, LoadError> {
        let Wanted { path, seen } = wanted;
        let (loaded, place) = OwnFile::read(&path, locks).map_err(|error| match error {
            LoadError::Read {
                kind: ErrorKind::NotFound,
                path,
            } if seen.is_some() => LoadError::ChosenIsGone { path },
            error => error,
        })?;
        let place = Arc::new(place);
        let copy = KeptCopy::opened(&path, (&place, &loaded), seen);
        let found = copy.as_ref().and_then(|copy| copy.work().own());
        if seen.is_some() && seen != found {
            return Err(LoadError::NotTheChosen { path });
        }
        let beside_its_file = copy.as_ref().map_or(BesideItsFile::Newest, |copy| {
            let copy = copy.clone();
            let asked = within(&|| FORMER_ANSWERS_WITHIN, move || copy.beside_its_file());
            // Не дождались — это не «новее там ничего нет».
            asked.unwrap_or(BesideItsFile::Unknown)
        });
        let marks = copy.as_ref().map(|copy| copy.work().clone());
        Ok(Self {
            seen,
            marks: marks.unwrap_or(loaded.marks),
            beside_its_file,
            copy,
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

    /// Какой проект просили открыть: попросить его можно ещё раз, и это будет по-прежнему он.
    pub fn wanted(&self) -> Wanted {
        Wanted {
            path: self.path.clone(),
            seen: self.seen,
        }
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
        let whole = self.document.clone();
        let opened = Opened {
            document: self.document.document,
            origin,
            variants: self.document.variants,
            untied: self.untied,
        };
        let at = At {
            lives,
            look,
            whole,
            marks: self.marks,
            physics_left_at: self.physics_left_at,
        };
        (opened, at)
    }
}
