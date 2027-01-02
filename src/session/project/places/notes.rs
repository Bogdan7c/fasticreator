//! Записки самим себе в личном месте программы: каждая — свой маленький файл. Две программы друг друга не ждут и чужого не затирают, а испорченная записка стоит одного лишнего вопроса.
//!
//! Записок три вида: ответы человека ([`answers`](super::answers)), папки с копиями ([`folders`](super::folders)) и места, куда работу собрались записать
//! ([`destinations`](super::destinations)).
use crate::terminal::say;
use document::atomic_file::replace_private;
use document::disk;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Всё ли в записке разобралось. Испорченная отметка читается как «о работе ничего не известно», и такая записка молча не касалась бы никого.
pub(super) trait Whole {
    fn is_whole(&self) -> bool;
}

/// Записки одного вида из одной папки.
#[derive(Debug)]
pub(super) struct Notes<Note> {
    pub known: Vec<(PathBuf, Note)>,
    /// Испорченные: что в них было сказано, уже не узнать никому.
    pub damaged: Vec<PathBuf>,
    /// Диск не отдал. В другой раз, может быть, и отдаст.
    pub refused: Vec<PathBuf>,
}

impl<Note> Default for Notes<Note> {
    fn default() -> Self {
        Self {
            known: Vec::new(),
            damaged: Vec::new(),
            refused: Vec::new(),
        }
    }
}

impl<Note> Notes<Note> {
    /// Всё ли, что здесь записано, известно. Спросить лишний раз можно и не зная, а прятать и убирать копию — нет.
    pub fn are_whole(&self) -> bool {
        self.damaged.is_empty() && self.refused.is_empty()
    }

    /// Испорченная записка не скажет уже ничего, а сомневаться из-за неё пришлось бы при каждом запуске. О том, что она была, человеку к этому мигу сказано.
    pub fn forgets_damaged(&self) {
        for path in &self.damaged {
            say(format_args!(
                "A damaged note about a kept copy is forgotten: it will be asked about again"
            ));
            if let Err(error) = disk::remove_file(path) {
                say(format_args!("It stays: {error}"));
            }
        }
    }

    /// Что не прочлось, почему бы ни было.
    pub fn unread(&self) -> impl Iterator<Item = &PathBuf> {
        self.damaged.iter().chain(&self.refused)
    }
}

/// Читает записки, имена которых кончаются на `ending`. Папки нет — нет и записок, а не прочлась сама папка — она же и названа среди того, чего диск не отдал.
pub(super) fn notes_in<Note: DeserializeOwned + Whole>(folder: &Path, ending: &str) -> Notes<Note> {
    let mut notes = Notes::default();
    let entries = match disk::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return notes,
        Err(_) => {
            notes.refused.push(folder.to_owned());
            return notes;
        }
    };
    for entry in entries {
        let Ok(path) = entry.map(|entry| entry.path()) else {
            notes.refused.push(folder.to_owned());
            continue;
        };
        if !path.to_str().is_some_and(|name| name.ends_with(ending)) {
            continue;
        }
        match disk::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(note) if Note::is_whole(&note) => notes.known.push((path, note)),
                Ok(_) | Err(_) => notes.damaged.push(path),
            },
            // Её только что убрали.
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => notes.refused.push(path),
        }
    }
    notes
}

/// Записывает. `false` — не легла: диск не дал или такого текстом не записать.
pub(super) fn write_note(path: &Path, note: &(impl Serialize + ?Sized)) -> bool {
    let bytes = serde_json::to_vec(note);
    bytes.is_ok_and(|bytes| replace_private(path, &bytes).is_ok())
}
