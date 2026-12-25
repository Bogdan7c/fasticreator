//! Шрифты, которые пользователь добавил файлом: их папка и пополнение.
//!
//! Копия файла лежит в папке редактора, поэтому шрифт виден во всех проектах и не пропадёт
//! вместе с загрузками. В сам проект шрифт не кладётся: проект хранит только имя.
use crate::atomic_file;
use lettering::{FontError, Fonts};
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

const APP_FOLDER: &str = "fasticut";
const FONTS_FOLDER: &str = "fonts";

/// Почему шрифт не добавлен.
#[derive(Debug)]
pub enum ShelfError {
    Unreadable(std::io::Error),
    WrongFile(FontError),
}

/// Добавленный шрифт.
#[derive(Debug)]
pub struct AddedFont {
    pub families: Vec<String>,
    /// Почему не вышло сохранить копию. Шрифт работает, но после перезапуска его не будет.
    pub unsaved: Option<std::io::Error>,
}

/// Папка, где программа хранит своё: шрифты и записи несохранённых проектов.
pub fn data_folder() -> Option<PathBuf> {
    let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share"));
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(home);
    Some(base?.join(APP_FOLDER))
}

/// Папка добавленных шрифтов.
#[derive(Debug, Clone, Default)]
pub struct FontShelf {
    /// `None` — хранить негде: шрифты живут до закрытия окна.
    folder: Option<PathBuf>,
}

impl FontShelf {
    pub fn system() -> Self {
        Self {
            folder: data_folder().map(|data| data.join(FONTS_FOLDER)),
        }
    }

    /// `None` — хранить негде.
    pub const fn in_folder(folder: Option<PathBuf>) -> Self {
        Self { folder }
    }

    #[cfg(test)]
    pub fn at(folder: PathBuf) -> Self {
        Self::in_folder(Some(folder))
    }

    /// Где лежат добавленные шрифты.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// Подключает папку к общему каталогу шрифтов. Вызывается в начале программы.
    pub fn connect(&self) {
        if let Some(folder) = &self.folder {
            Fonts::take_imported_from(folder.clone());
        }
    }

    /// Добавляет шрифт из файла в `fonts` и оставляет себе копию. Отдаёт имена семейств.
    pub fn add(&self, file: &Path, fonts: &Fonts) -> Result<AddedFont, ShelfError> {
        let bytes = std::fs::read(file).map_err(ShelfError::Unreadable)?;
        self.take(file, bytes, fonts)
    }

    /// То же, когда содержимое уже прочитано; `file` нужен ради имени копии.
    pub fn take(
        &self,
        file: &Path,
        bytes: Vec<u8>,
        fonts: &Fonts,
    ) -> Result<AddedFont, ShelfError> {
        let families = fonts.import(bytes.clone()).map_err(ShelfError::WrongFile)?;
        let kept = self
            .folder
            .as_ref()
            .map_or(Ok(()), |folder| keep(folder, file, &bytes));
        Ok(AddedFont {
            families,
            unsaved: kept.err(),
        })
    }
}

/// Кладёт копию файла. Другой шрифт с таким же именем файла остаётся на месте.
fn keep(folder: &Path, file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let part = |part: Option<&OsStr>| part.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, extension) = (part(file.file_stem()), part(file.extension()));
    let mut number = 1;
    let place = loop {
        let name = match number {
            1 => format!("{stem}.{extension}"),
            copy => format!("{stem} {copy}.{extension}"),
        };
        let place = folder.join(name);
        match std::fs::read(&place) {
            // Этот самый шрифт уже добавляли.
            Ok(kept) if kept == bytes => return Ok(()),
            Ok(_) => number += 1,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break place,
            Err(error) => return Err(error),
        }
    };
    atomic_file::replace(&place, bytes).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    const MONO: &[u8] = include_bytes!("theme/fonts/JetBrainsMono-Regular.ttf");

    #[test]
    fn an_added_font_is_kept_once_and_a_namesake_does_not_replace_it() {
        let folder = TempDir::new("font-shelf");
        let shelf = FontShelf::at(folder.file("fonts"));
        let file = folder.file("font.ttf");
        std::fs::write(&file, MONO).unwrap();
        let fonts = Fonts::new();
        let added = shelf.add(&file, &fonts).unwrap();
        assert!(added.unsaved.is_none() && fonts.has_family(&added.families[0]));
        shelf.add(&file, &fonts).unwrap();
        let kept = || std::fs::read_dir(folder.file("fonts")).unwrap().count();
        assert_eq!(kept(), 1);
        std::fs::write(&file, lettering::DEFAULT_FONT).unwrap();
        shelf.add(&file, &fonts).unwrap();
        assert_eq!(kept(), 2);
        assert_eq!(
            std::fs::read(folder.file("fonts").join("font.ttf")).unwrap(),
            MONO
        );
    }

    #[test]
    fn a_font_whose_copy_was_not_kept_still_works() {
        let folder = TempDir::new("font-shelf-unsaved");
        let file = folder.file("font.ttf");
        std::fs::write(&file, MONO).unwrap();
        // На месте папки лежит файл: копию положить некуда.
        std::fs::write(folder.file("fonts"), b"").unwrap();
        let fonts = Fonts::new();
        let shelf = FontShelf::at(folder.file("fonts"));
        let added = shelf.add(&file, &fonts).unwrap();
        assert!(added.unsaved.is_some() && fonts.has_family(&added.families[0]));
    }

    #[test]
    fn a_wrong_file_is_refused_and_not_kept() {
        let folder = TempDir::new("font-shelf-wrong");
        let shelf = FontShelf::at(folder.file("fonts"));
        let file = folder.file("notes.txt");
        std::fs::write(&file, b"plain text").unwrap();
        let fonts = Fonts::new();
        assert!(matches!(
            shelf.add(&file, &fonts),
            Err(ShelfError::WrongFile(_))
        ));
        let absent = shelf.add(&folder.file("absent.ttf"), &fonts);
        assert!(matches!(absent, Err(ShelfError::Unreadable(_))));
        assert!(!folder.file("fonts").exists());
    }
}
