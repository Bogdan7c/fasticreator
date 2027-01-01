//! Папки, о которых система проверкам не расскажет: настоящего сетевого диска у них нет.
use notify::Event;
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// Почему новостей нет.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    /// Папка на сетевом диске: молчит всё, что в ней, и по виду диска это известно.
    Remote,
    /// Новости потерялись: система обещала рассказать и не рассказала о том, что лежит прямо в папке.
    Lost,
}

static FOLDERS: Mutex<Vec<(PathBuf, Why)>> = Mutex::new(Vec::new());

/// Пока он жив, папка молчит.
pub(crate) struct Deaf(PathBuf);

impl Deaf {
    pub fn remote(folder: &Path) -> Self {
        Self::of(folder, Why::Remote)
    }

    pub fn lost(folder: &Path) -> Self {
        Self::of(folder, Why::Lost)
    }

    fn of(folder: &Path, why: Why) -> Self {
        folders().push((folder.to_owned(), why));
        Self(folder.to_owned())
    }
}

impl Drop for Deaf {
    fn drop(&mut self) {
        folders().retain(|(folder, _)| *folder != self.0);
    }
}

fn folders() -> MutexGuard<'static, Vec<(PathBuf, Why)>> {
    FOLDERS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn is_remote(folder: &Path) -> bool {
    let known = folders();
    let mut remote = known.iter().filter(|(_, why)| *why == Why::Remote);
    remote.any(|(own, _)| folder.starts_with(own))
}

/// Промолчит ли система об этой перемене.
pub(super) fn is_unheard(event: &Event) -> bool {
    let known = folders();
    let is_silent = |changed: &PathBuf| {
        known.iter().any(|(own, why)| match why {
            Why::Remote => changed.starts_with(own),
            Why::Lost => changed == own || changed.parent() == Some(own),
        })
    };
    event.paths.iter().any(is_silent)
}
