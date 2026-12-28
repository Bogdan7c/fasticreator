//! Как называется файл проекта. Правило одно для человека и для чужой программы: другого имени диалог Open потом не покажет.
use super::home::Destination;
use crate::project_file::{FILE_EXTENSION, FORMER_FILE_EXTENSIONS};
use std::path::{Path, PathBuf};

/// Называется ли файл как проект. Прежние имена тоже годятся: проект остаётся на своём месте.
pub fn is_project_name(path: &Path) -> bool {
    let mut known = std::iter::once(FILE_EXTENSION).chain(FORMER_FILE_EXTENSIONS);
    let extension = path.extension();
    extension.is_some_and(|extension| known.any(|own| extension.eq_ignore_ascii_case(own)))
}

/// Место, которое человек выбрал в диалоге.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChosenFile {
    /// Имя набрали целиком. Такой файл уже был — диалог спросил, заменить ли.
    AsTyped(PathBuf),
    /// Расширение дописали мы, и о таком файле диалог не спрашивал: чужого там не заменят.
    Completed(PathBuf),
}

impl ChosenFile {
    pub fn of(typed: PathBuf) -> Self {
        if is_project_name(&typed) {
            return Self::AsTyped(typed);
        }
        let mut named = typed.into_os_string();
        named.push(".");
        named.push(FILE_EXTENSION);
        Self::Completed(named.into())
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::AsTyped(path) | Self::Completed(path) => path,
        }
    }

    pub fn destination(&self) -> Destination<'_> {
        match self {
            Self::AsTyped(path) => Destination::File(path),
            Self::Completed(path) => Destination::FreeFile(path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Проект с прежним расширением сохраняется на своё место: второго файла рядом не появляется.
    #[test]
    fn a_former_extension_is_kept_and_a_missing_one_is_added() {
        for known in ["/x/Trip.fcreator", "/x/Trip.fcut", "/x/Trip.OCUT"] {
            let chosen = ChosenFile::of(known.into());
            assert_eq!(chosen, ChosenFile::AsTyped(known.into()));
        }
        for unknown in ["/x/Trip", "/x/Trip v1.2"] {
            let named = format!("{unknown}.fcreator");
            let chosen = ChosenFile::of(unknown.into());
            assert_eq!(chosen, ChosenFile::Completed(named.into()));
        }
    }
}
