//! Где лежит открытый проект и как на него смотрели, когда записывали. Место одно на программу: окно, служба и чужие программы
//! пишут в один файл.
use crate::{
    editor::SaveTarget,
    model::window_view::WindowView,
    project_file::{FILE_EXTENSION, FORMER_FILE_EXTENSIONS},
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Копия стоит указателя.
#[derive(Clone, Debug, Default)]
pub struct ProjectHome(Arc<Mutex<Place>>);

#[derive(Debug, Default)]
struct Place {
    /// `None` — у проекта ещё нет файла.
    path: Option<PathBuf>,
    /// Взгляд, записанный в файле: чужая запись его не меняет.
    view: WindowView,
    /// Который это проект. Запись, начатая при прежнем, места нынешнего не меняет.
    turn: u64,
}

/// Запись, которая переселит проект в этот файл, если за это время его не сменили другим.
pub struct Moving {
    path: PathBuf,
    turn: u64,
}

impl ProjectHome {
    fn place(&self) -> MutexGuard<'_, Place> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn path(&self) -> Option<PathBuf> {
        self.place().path.clone()
    }

    pub fn view(&self) -> WindowView {
        self.place().view
    }

    pub fn starts_moving(&self, path: &Path) -> Moving {
        Moving {
            path: path.to_owned(),
            turn: self.place().turn,
        }
    }

    /// Файл записан.
    pub fn moved(&self, moving: Moving) {
        let mut place = self.place();
        if place.turn == moving.turn {
            place.path = Some(moving.path);
        }
    }

    /// Окно записало проект сюда само, вместе со своим взглядом.
    pub fn is_written(&self, path: &Path, view: WindowView) {
        let mut place = self.place();
        place.path = Some(path.to_owned());
        place.view = view;
    }

    /// Открыт другой проект. `None` — новый, без файла.
    pub fn settle(&self, at: Option<(PathBuf, WindowView)>) {
        let (path, view) = at.unzip();
        let mut place = self.place();
        *place = Place {
            path,
            view: view.unwrap_or_default(),
            turn: place.turn + 1,
        };
    }

    /// Тот ли это файл, в котором проект лежит. Ссылки раскрываются: имя другое, а файл может быть тот же.
    pub fn is_at(&self, path: &Path) -> bool {
        self.path().is_some_and(|own| is_same_file(&own, path))
    }

    /// Чем станет запись по этому пути: своим файлом или копией. У ещё не записанного проекта любой файл — свой.
    pub fn target(&self, path: &Path) -> SaveTarget {
        match self.path() {
            Some(own) if !is_same_file(&own, path) => SaveTarget::OtherFile,
            _ => SaveTarget::OwnFile,
        }
    }
}

fn is_same_file(own: &Path, chosen: &Path) -> bool {
    own == chosen
        || matches!((own.canonicalize(), chosen.canonicalize()), (Ok(own), Ok(chosen)) if own == chosen)
}

/// Называется ли файл как проект. Другое имя не нашёл бы диалог Open.
pub fn is_project_name(path: &Path) -> bool {
    let mut known = std::iter::once(FILE_EXTENSION).chain(FORMER_FILE_EXTENSIONS);
    let extension = path.extension();
    extension.is_some_and(|extension| known.any(|own| extension.eq_ignore_ascii_case(own)))
}
