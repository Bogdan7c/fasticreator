//! Папки проектов, рядом с которыми оставили копии.
//!
//! Личная папка бывает закрыта, и копия ложится рядом с проектом. Следующий запуск узнает о ней отсюда, а не из списка недавних проектов: его человек вправе выключить и
//! очистить, а работа от этого пропадать не должна. Записывают папку раньше, чем кладут в неё копию.
//!
//! Папка — свой маленький файл в личном месте, как и ответ. Уходит он, когда копий в ней точно нет. Диск не ответил, вынут или на его месте пусто — это ещё не «нет».
use super::{
    Lifetime, PLACES_ANSWER_WITHIN, SafePlaces,
    notes::{Notes, Whole, notes_in, write_note},
};
use crate::{project_file::FilePrint, session::project::within, terminal::say};
use document::disk;
use std::path::{Path, PathBuf};

/// Чем кончаются имена записей о папках.
const FOLDER: &str = ".folder";

/// Папка названа целиком или не названа вовсе.
impl Whole for PathBuf {
    fn is_whole(&self) -> bool {
        true
    }
}

fn name_of(folder: &Path) -> String {
    let print = FilePrint::of(folder.as_os_str().as_encoded_bytes());
    format!(".{print}{FOLDER}")
}

pub(super) fn folders_in(place: &Path) -> Notes<PathBuf> {
    notes_in(place, FOLDER)
}

/// Запись о папке. Пока копию кладут, соседняя программа могла решить, что копий здесь нет, и убрать её.
pub(super) struct Noted {
    record: PathBuf,
    folder: PathBuf,
}

impl Noted {
    /// Копия легла. Записи уже нет — её возвращают.
    pub fn is_still_there(&self) {
        if !disk::exists(&self.record).unwrap_or(false) {
            write_note(&self.record, &self.folder);
        }
    }
}

impl SafePlaces {
    /// Запоминает папку в первом личном месте, которое примет, а лучше — в том, которое переживёт перезагрузку. Зависшее место остальных не задерживает: потому копия и ложится не в
    /// него. `None` — не приняло ни одно. Копию всё равно кладут, но сама она уже не найдётся, и человеку об этом говорят ([`Self::finds_again`]).
    pub(super) fn notes_folder(&self, folder: &Path) -> Option<Noted> {
        let notes_in_a_place = |wanted: Lifetime| {
            self.known().find_map(|place| {
                let (record, folder) = (place.folder.join(name_of(folder)), folder.to_owned());
                let noting = move || {
                    let is_noted = place.lifetime().suits(wanted)
                        && place.prepare().is_ok()
                        && write_note(&record, &folder);
                    is_noted.then_some(Noted { record, folder })
                };
                within(&|| PLACES_ANSWER_WITHIN, noting).flatten()
            })
        };
        let noted = notes_in_a_place(Lifetime::Lasting);
        let noted = noted.or_else(|| notes_in_a_place(Lifetime::UntilRestart));
        if noted.is_none() {
            say(format_args!(
                "A folder with a kept copy was not written down"
            ));
        }
        noted
    }

    /// Найдёт ли эту копию следующий запуск сам, пока она цела: лежит она в личном месте, рядом с недавним проектом или в папке, которую запомнили не хуже, чем положили саму копию.
    /// Спрашивает диск.
    pub(in super::super) fn finds_again(&self, copy: &Path) -> bool {
        let Some(folder) = copy.parent() else {
            return false;
        };
        let mut recent = self.recent.iter().filter_map(|file| file.parent());
        if self.known().any(|place| place.folder == folder) || recent.any(|near| near == folder) {
            return true;
        }
        let lasts = |lifetime| lifetime == Lifetime::Lasting;
        let must_last = lasts(self.lifetime_of(copy));
        self.known().any(|place| {
            let is_noted = disk::exists(place.folder.join(name_of(folder))).unwrap_or(false);
            is_noted && (!must_last || lasts(place.lifetime()))
        })
    }

    #[cfg(test)]
    pub fn will_find(&self, copy: &Path) -> bool {
        self.finds_again(copy)
    }

    /// Копий в этой папке точно нет: она просмотрена вся. `is_empty` смотрит на неё ещё раз, когда записи уже не стало: пока её убирали, копия могла и лечь.
    pub(super) fn forgets_folder(&self, folder: &Path, is_empty: impl Fn() -> bool) {
        let records = self.known().map(|place| place.folder.join(name_of(folder)));
        for record in records.filter(|record| disk::exists(record).unwrap_or(false)) {
            if disk::remove_file(&record).is_ok() && !is_empty() {
                write_note(&record, folder);
            }
        }
    }
}
