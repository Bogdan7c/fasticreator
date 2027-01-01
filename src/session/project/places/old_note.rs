//! Записка о копии от прежних сборок. Раньше всё о копии было сказано в соседнем файле `.имя.note`, теперь — в ней самой.
//!
//! Её только читают и убирают вместе с копией, чтобы работа, которую спасла прежняя сборка, не пропала. Выбросить этот файл можно, когда таких копий уже ни у
//! кого не осталось: через год после первого выпуска с пометками внутри (они появились в январе 2027).
use crate::project_file::{FilePrint, WorkMark, WorkMarks};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Чем кончаются имена записок.
pub(super) const NOTE: &str = ".note";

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
    /// Записка об этой самой копии. `None` — её нет, она испорчена или под этим именем лежит уже другое. Читает файл целиком: иначе этого не узнать.
    pub fn about(copy: &Path) -> Option<Self> {
        let bytes = fs::read(Self::beside(copy)).ok()?;
        let note: Self = serde_json::from_slice(&bytes).ok()?;
        let is_about_it = || FilePrint::on_disk(copy).ok().flatten() == Some(note.print);
        let note = (!note.is_project && is_about_it()).then_some(note)?;
        let marks = match note.marks.is_empty() {
            // Первые сборки отметок не ставили. Место такой работы — само её содержимое.
            true => WorkMarks::none().continued(WorkMark::of_unmarked(note.print)),
            false => note.marks,
        };
        Some(Self { marks, ..note })
    }

    /// Убирает записку о файле, которого больше нет. Чаще всего нет и записки.
    pub fn forget(copy: &Path) {
        // Не убралась — не беда: без копии она ничего не значит.
        let _ = fs::remove_file(Self::beside(copy));
    }

    fn beside(copy: &Path) -> PathBuf {
        let mut name = std::ffi::OsString::from(".");
        name.push(copy.file_name().unwrap_or_default());
        name.push(NOTE);
        copy.with_file_name(name)
    }
}
