//! Папки проектов, рядом с которыми оставили копии.
//!
//! Личная папка бывает закрыта, и копия ложится рядом с проектом. Следующий запуск узнает о ней отсюда, а не из списка недавних проектов: его человек вправе выключить и
//! очистить, а работа от этого пропадать не должна. Записывают папку раньше, чем кладут в неё копию.
//!
//! Папка — свой маленький файл в личном месте, как и ответ. Уходит он, когда копий в ней точно нет. Диск не ответил, вынут или на его месте пусто — это ещё не «нет».
use super::{PLACES_ANSWER_WITHIN, SafePlaces};
use crate::{project_file::FilePrint, session::project::within, terminal::say};
use document::atomic_file::replace_private;
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Чем кончаются имена записей о папках.
const FOLDER: &str = ".folder";

fn name_of(folder: &Path) -> String {
    let print = FilePrint::of(folder.as_os_str().as_encoded_bytes());
    format!(".{print}{FOLDER}")
}

/// Папки, которые помнят в одном месте.
#[derive(Debug, Default)]
pub(super) struct Folders {
    pub known: Vec<PathBuf>,
    /// Записи, которые не прочлись: о каких папках они, неизвестно.
    pub unread: Vec<PathBuf>,
}

pub(super) fn folders_in(place: &Path) -> Folders {
    let mut folders = Folders::default();
    // Не читается само место — об этом скажет тот, кто его осматривает.
    let entries = fs::read_dir(place).into_iter().flatten().flatten();
    for path in entries.map(|entry| entry.path()) {
        if !path.to_str().is_some_and(|name| name.ends_with(FOLDER)) {
            continue;
        }
        match fs::read(&path) {
            // Её только что убрали: копий там больше нет.
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            read => match read
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            {
                Some(folder) => folders.known.push(folder),
                None => folders.unread.push(path),
            },
        }
    }
    folders
}

/// Запись о папке. Пока копию кладут, соседняя программа могла решить, что копий здесь нет, и убрать её.
pub(super) struct Noted {
    record: PathBuf,
    folder: PathBuf,
}

impl Noted {
    /// Копия легла. Записи уже нет — её возвращают.
    pub fn is_still_there(&self) {
        if !self.record.exists() {
            write(&self.record, &self.folder);
        }
    }
}

fn write(record: &Path, folder: &Path) -> bool {
    // Имени, которого не записать текстом, здесь не запомнить.
    let bytes = serde_json::to_vec(folder);
    bytes.is_ok_and(|bytes| replace_private(record, &bytes).is_ok())
}

impl SafePlaces {
    /// Запоминает папку в первом личном месте, которое примет. Зависшее место остальных не задерживает: потому копия и ложится не в него. `None` — не приняло ни
    /// одно. Копию всё равно кладут: найдут её хотя бы тогда, когда откроют сам проект.
    pub(super) fn notes_folder(&self, folder: &Path) -> Option<Noted> {
        let noted = self.known().find_map(|place| {
            let (record, folder) = (place.folder.join(name_of(folder)), folder.to_owned());
            let noting = move || {
                let is_noted = place.prepare().is_ok() && write(&record, &folder);
                is_noted.then_some(Noted { record, folder })
            };
            within(&|| PLACES_ANSWER_WITHIN, noting).flatten()
        });
        if noted.is_none() {
            say(format_args!(
                "A folder with a kept copy was not written down"
            ));
        }
        noted
    }

    /// Копий в этой папке точно нет: она просмотрена вся. `is_empty` смотрит на неё ещё раз, когда записи уже не стало: пока её убирали, копия могла и лечь.
    pub(super) fn forgets_folder(&self, folder: &Path, is_empty: impl Fn() -> bool) {
        let records = self.known().map(|place| place.folder.join(name_of(folder)));
        for record in records.filter(|record| record.exists()) {
            if fs::remove_file(&record).is_ok() && !is_empty() {
                write(&record, folder);
            }
        }
    }
}
