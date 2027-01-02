//! Записка о копии от прежних сборок. Раньше всё о копии было сказано в соседнем файле `.имя.note`, теперь — в ней самой.
//!
//! Её только читают и убирают вместе с копией, чтобы работа, которую спасла прежняя сборка, не пропала. Выбросить этот файл можно, когда таких копий уже ни у
//! кого не осталось: через год после первого выпуска с пометками внутри (они появились в январе 2027).
use crate::project_file::{FilePrint, WorkMark, WorkMarks};
use document::disk;
use serde::Deserialize;
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Чем кончаются имена записок.
pub(super) const NOTE: &str = ".note";

/// Записка есть, а прочесть её не вышло.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) struct UnreadNote;

#[derive(Debug, Deserialize)]
pub(in super::super) struct OldNote {
    pub former: Option<PathBuf>,
    /// Говорить о копии не просили: человек о ней знает или от неё отказался.
    pub is_told: bool,
    /// Что записали в саму копию.
    print: FilePrint,
    #[serde(default)]
    pub marks: WorkMarks,
    #[serde(default)]
    pub is_discarded: bool,
    /// Рядом лежит обычный проект, а не копия.
    #[serde(default)]
    is_project: bool,
}

impl OldNote {
    /// Записка об этой самой копии. `None` — её нет или под этим именем лежит уже другое. Читает файл целиком: иначе этого не узнать.
    pub fn beside_of(copy: &Path) -> Result<Option<Self>, UnreadNote> {
        let bytes = match disk::read(Self::beside(copy)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(UnreadNote),
        };
        let note: Self = serde_json::from_slice(&bytes).map_err(|_| UnreadNote)?;
        let lies = FilePrint::on_disk(copy).map_err(|_| UnreadNote)?;
        if note.is_project || lies != Some(note.print) {
            return Ok(None);
        }
        let marks = match note.marks.is_empty() {
            // Первые сборки отметок не ставили. Место такой работы — само её содержимое.
            true => WorkMarks::none().continued(WorkMark::of_unmarked(note.print)),
            false => note.marks,
        };
        Ok(Some(Self { marks, ..note }))
    }

    /// То же для того, кто копию открывает: не прочлась записка — открывают обычный проект.
    pub fn about(copy: &Path) -> Option<Self> {
        Self::beside_of(copy).ok().flatten()
    }

    /// Убирает записку о файле, которого больше нет. Чаще всего нет и записки.
    pub fn forget(copy: &Path) {
        // Не убралась — не беда: без копии она ничего не значит.
        let _ = disk::remove_file(Self::beside(copy));
    }

    fn beside(copy: &Path) -> PathBuf {
        let mut name = std::ffi::OsString::from(".");
        name.push(copy.file_name().unwrap_or_default());
        name.push(NOTE);
        copy.with_file_name(name)
    }
}
