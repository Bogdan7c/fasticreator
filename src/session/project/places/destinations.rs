//! Куда работу собрались записать: новое место проекта, названное в «Save as» или при первом сохранении.
//!
//! Копии, которые легли раньше, об этом месте не знают ничего. Убьют программу сразу после записи — следующий запуск не догадался бы заглянуть в новый файл и предложил бы старую
//! работу вместо сохранённой. Поэтому место запоминают раньше, чем в него пишут, и не зависит это ни от списка недавних проектов, ни от самой записи.
//!
//! Записка ничего не обещает, она только говорит, куда посмотреть: лежит ли там работа, решает сам файл. Уходит записка, когда копий той же работы не осталось.
use super::{
    PLACES_ANSWER_WITHIN, SafePlaces,
    notes::{Notes, Whole, notes_in, write_note},
};
use crate::{
    project_file::{FilePrint, WorkMarks},
    session::project::within,
    terminal::say,
};
use document::disk;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Чем кончаются имена этих записок.
const ENDING: &str = ".saved-to";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Destination {
    /// Работа, которую туда записывают, вместе со всем, от чего она пошла.
    about: WorkMarks,
    pub file: PathBuf,
}

impl Whole for Destination {
    fn is_whole(&self) -> bool {
        self.about.own().is_some()
    }
}

impl Destination {
    /// Могла ли работа этой копии лечь в тот файл.
    pub fn is_about(&self, work: &WorkMarks) -> bool {
        self.about.cover_all(work)
    }
}

pub(super) fn destinations_in(folder: &Path) -> Notes<Destination> {
    notes_in(folder, ENDING)
}

impl SafePlaces {
    /// Запоминает место в первой личной папке, которая примет. Зависшая остальных не задерживает. Не приняла ни одна — пишут всё равно: пропасть от этого ничего не может, а лишний раз
    /// о копии спросят, только если программу убьют в ближайшее мгновение.
    pub(in super::super) fn notes_destination(&self, about: &WorkMarks, file: &Path) {
        let print = FilePrint::of(file.as_os_str().as_encoded_bytes());
        let name = format!(".{print}{ENDING}");
        let note = Destination {
            about: about.clone(),
            file: file.to_owned(),
        };
        let is_noted = self.known().any(|place| {
            let (path, note) = (place.folder.join(&name), note.clone());
            let noting = move || place.prepare().is_ok() && write_note(&path, &note);
            within(&|| PLACES_ANSWER_WITHIN, noting).unwrap_or(false)
        });
        if !is_noted {
            say(format_args!(
                "The new place of the project was not written down"
            ));
        }
    }

    /// Все файлы, в которых могла оказаться работа этой копии, кроме тех, что названы в ней самой.
    pub(super) fn destinations_of(&self, work: &WorkMarks) -> Vec<PathBuf> {
        let all = self
            .known()
            .flat_map(|place| destinations_in(&place.folder).known);
        let about_it = all.filter(|(_, note)| note.is_about(work));
        about_it.map(|(_, note)| note.file).collect()
    }

    /// Убирает записки, которые не касаются ни одной из оставшихся копий.
    pub(super) fn forgets_spare_destinations(&self, left: &[WorkMarks]) {
        for (path, note) in self
            .known()
            .flat_map(|place| destinations_in(&place.folder).known)
        {
            if !left.iter().any(|work| note.is_about(work))
                && let Err(error) = disk::remove_file(path)
            {
                say(format_args!(
                    "A spare note about a saved project stays: {error}"
                ));
            }
        }
    }
}
