//! Как называется файл проекта. Правило одно для человека и для чужой программы: другого имени диалог Open потом не покажет.
use super::home::Destination;
use crate::project_file::{FILE_EXTENSION, FORMER_FILE_EXTENSIONS, FilePrint};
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
    /// Такой файл уже был, и диалог спросил, заменить ли. Согласие — на то, что лежало там тогда.
    Agreed { path: PathBuf, seen: FilePrint },
    /// Согласия заменить чужое здесь нет: место было свободно, расширение дописали мы, и о таком файле диалог не спрашивал, или запись
    /// уже сорвалась, а положить туда с тех пор могли что угодно.
    OnlyIfFree(PathBuf),
}

impl ChosenFile {
    /// `typed` набрали только что. Смотрит на диск, поэтому зовут в потоке диалога и сразу: позже там могло бы лежать уже не то, о чём
    /// человека спросили.
    pub fn of(typed: PathBuf) -> Self {
        if is_project_name(&typed) {
            // Файл, который не прочесть, потом не сверить, и заменять его не станут.
            return match FilePrint::on_disk(&typed) {
                Ok(Some(seen)) => Self::Agreed { path: typed, seen },
                Ok(None) | Err(_) => Self::OnlyIfFree(typed),
            };
        }
        let mut named = typed.into_os_string();
        named.push(".");
        named.push(FILE_EXTENSION);
        Self::OnlyIfFree(named.into())
    }

    /// Попытка была. Согласие заменить чужое на неё и ушло: следующей хватит только свободного места.
    #[must_use]
    pub fn once_tried(self) -> Self {
        match self {
            Self::Agreed { path, .. } | Self::OnlyIfFree(path) => Self::OnlyIfFree(path),
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Agreed { path, .. } | Self::OnlyIfFree(path) => path,
        }
    }

    pub fn destination(&self) -> Destination<'_> {
        match self {
            Self::Agreed { path, seen } => Destination::Replacing { path, seen: *seen },
            Self::OnlyIfFree(path) => Destination::FreeFile(path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    /// Проект с прежним расширением сохраняется на своё место: второго файла рядом не появляется.
    #[test]
    fn a_former_extension_is_kept_and_a_missing_one_is_added() {
        for known in ["/x/Trip.fcreator", "/x/Trip.fcut", "/x/Trip.OCUT"] {
            let chosen = ChosenFile::of(known.into());
            assert_eq!(chosen, ChosenFile::OnlyIfFree(known.into()));
        }
        for unknown in ["/x/Trip", "/x/Trip v1.2"] {
            let named = format!("{unknown}.fcreator");
            let chosen = ChosenFile::of(unknown.into());
            assert_eq!(chosen, ChosenFile::OnlyIfFree(named.into()));
        }
    }

    /// Согласием имя становится, только если такой файл есть, и помнит, что в нём лежало.
    #[test]
    fn only_a_file_that_was_there_is_agreed_to_be_replaced() {
        let folder = TempDir::new("chosen-file");
        let path = folder.file("film.fcreator");
        std::fs::write(&path, "their work").unwrap();
        let agreed = ChosenFile::of(path.clone());
        let seen = FilePrint::of(b"their work");
        let path_again = path.clone();
        assert_eq!(agreed, ChosenFile::Agreed { path, seen });
        assert_eq!(agreed.once_tried(), ChosenFile::OnlyIfFree(path_again));
        // О файле, расширение которому дописали мы, диалог не спрашивал.
        let completed = ChosenFile::of(folder.file("film"));
        assert!(matches!(completed, ChosenFile::OnlyIfFree(_)));
    }
}
