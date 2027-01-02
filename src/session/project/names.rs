//! Как называется файл проекта. Правило одно для человека и для чужой программы: другого имени диалог Open потом не покажет.
use crate::project_file::{
    FILE_EXTENSION, FORMER_FILE_EXTENSIONS, FilePrint, WorkMark, real_place,
};
use std::path::{Path, PathBuf};

/// Называется ли файл как проект. Прежние имена тоже годятся: проект остаётся на своём месте.
pub fn is_project_name(path: &Path) -> bool {
    let mut known = std::iter::once(FILE_EXTENSION).chain(FORMER_FILE_EXTENSIONS);
    let extension = path.extension();
    extension.is_some_and(|extension| known.any(|own| extension.eq_ignore_ascii_case(own)))
}

/// Место файла. Куда ведёт имя, узнают у диска, и делают это там, где место называют: дальше его передают и туда, где диска ждать нельзя.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    /// Имя, под которым файл знает человек: возможно, ссылка.
    path: PathBuf,
    real: PathBuf,
}

impl Spot {
    /// Спрашивает диск.
    pub fn of(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let real = real_place(&path);
        Self { path, real }
    }

    /// Куда ведёт имя, уже известно.
    pub(super) const fn known(path: PathBuf, real: PathBuf) -> Self {
        Self { path, real }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn real(&self) -> &Path {
        &self.real
    }

    pub(super) fn into_parts(self) -> (PathBuf, PathBuf) {
        (self.path, self.real)
    }
}

/// Куда писать.
#[derive(Debug, Clone)]
pub enum Destination {
    /// Туда, где проект лежит сейчас. Место узнают вместе со снимком: заранее взятое могло стать чужим.
    OwnFile,
    /// Сюда, если здесь по-прежнему лежит `seen`: о замене этого спросили, и согласие получили.
    Replacing { spot: Spot, seen: FilePrint },
    /// Сюда, если место свободно или файл и так свой.
    FreeFile(Spot),
}

impl Destination {
    /// Спрашивает у диска, куда ведёт имя.
    pub fn free(path: &Path) -> Self {
        Self::FreeFile(Spot::of(path))
    }

    /// То же.
    pub fn replacing(path: &Path, seen: FilePrint) -> Self {
        let spot = Spot::of(path);
        Self::Replacing { spot, seen }
    }
}

/// Какой проект открыть.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub path: PathBuf,
    /// Что там лежало, когда этот файл выбрали. Окажется другое — открывать не его. `None` — просили файл с этим именем, что бы в нём ни было.
    pub seen: Option<WorkMark>,
}

impl From<PathBuf> for Wanted {
    fn from(path: PathBuf) -> Self {
        Self { path, seen: None }
    }
}

/// Место, которое человек выбрал в диалоге.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenFile {
    spot: Spot,
    /// Что лежало там, когда диалог спросил, заменить ли: согласие — на это. `None` — заменять чужое не разрешали: место было свободно,
    /// расширение дописали мы, и о таком файле диалог не спрашивал, или запись уже сорвалась, а положить туда с тех пор могли что угодно.
    agreed: Option<FilePrint>,
}

impl ChosenFile {
    /// `typed` набрали только что. Смотрит на диск, поэтому зовут в потоке диалога и сразу: позже там могло бы лежать уже не то, о чём
    /// человека спросили.
    pub fn of(typed: PathBuf) -> Self {
        if is_project_name(&typed) {
            // Файл, который не прочесть, потом не сверить, и заменять его не станут.
            let agreed = FilePrint::on_disk(&typed).ok().flatten();
            let spot = Spot::of(typed);
            return Self { spot, agreed };
        }
        let mut named = typed.into_os_string();
        named.push(".");
        named.push(FILE_EXTENSION);
        Self {
            spot: Spot::of(named),
            agreed: None,
        }
    }

    /// Заменить то, что здесь видели, человек согласился в самом редакторе.
    pub(super) const fn agreed(spot: Spot, seen: FilePrint) -> Self {
        let agreed = Some(seen);
        Self { spot, agreed }
    }

    /// Попытка была. Согласие заменить чужое на неё и ушло: следующей хватит только свободного места.
    #[must_use]
    pub fn once_tried(self) -> Self {
        Self {
            agreed: None,
            ..self
        }
    }

    pub fn path(&self) -> &Path {
        self.spot.path()
    }

    pub fn destination(&self) -> Destination {
        let spot = self.spot.clone();
        match self.agreed {
            Some(seen) => Destination::Replacing { spot, seen },
            None => Destination::FreeFile(spot),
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
            assert_eq!((chosen.path(), chosen.agreed), (Path::new(known), None));
        }
        for unknown in ["/x/Trip", "/x/Trip v1.2"] {
            let named = format!("{unknown}.fcreator");
            let chosen = ChosenFile::of(unknown.into());
            assert_eq!((chosen.path(), chosen.agreed), (Path::new(&named), None));
        }
    }

    /// Согласием имя становится, только если такой файл есть, и помнит, что в нём лежало.
    #[test]
    fn only_a_file_that_was_there_is_agreed_to_be_replaced() {
        let folder = TempDir::new("chosen-file");
        let path = folder.file("film.fcreator");
        std::fs::write(&path, "their work").unwrap();
        let agreed = ChosenFile::of(path.clone());
        assert_eq!(agreed.path(), path);
        assert_eq!(agreed.agreed, Some(FilePrint::of(b"their work")));
        assert_eq!(agreed.once_tried().agreed, None);
        // О файле, расширение которому дописали мы, диалог не спрашивал.
        let completed = ChosenFile::of(folder.file("film"));
        assert_eq!((completed.path(), completed.agreed), (&*path, None));
    }
}
