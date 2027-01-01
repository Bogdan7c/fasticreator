//! Шрифты, которые пользователь добавил файлом: их папка и пополнение.
//!
//! Копия файла лежит в папке редактора, поэтому шрифт виден во всех проектах и не пропадёт
//! вместе с загрузками. В сам проект шрифт не кладётся: проект хранит только имя.
use crate::{
    personal_file::{self, IfTaken, Kept},
    personal_home::Home,
};
use document::file_stamp::FileStamp;
use lettering::{FontError, Fonts, families_in, read_font};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const FONTS_FOLDER: &str = "fonts";

/// Почему шрифт не добавлен.
#[derive(Debug)]
pub enum ShelfError {
    WrongFile(FontError),
}

/// Добавленный шрифт.
#[derive(Debug)]
pub struct AddedFont {
    pub families: Vec<String>,
    /// Куда легла копия.
    pub kept: Option<Kept>,
    /// Почему не вышло сохранить копию. Шрифт работает, но после перезапуска его не будет.
    pub unsaved: Option<std::io::Error>,
}

/// Папка, где программа хранит своё: шрифты и записи несохранённых проектов.
pub fn data_folder() -> Option<PathBuf> {
    Home::Own.folder()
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
    #[cfg(test)]
    pub fn add(&self, file: &Path, fonts: &Fonts) -> Result<AddedFont, ShelfError> {
        self.take(file, std::fs::read(file).unwrap(), fonts)
    }

    /// То же, когда содержимое уже прочитано; `file` нужен ради имени копии. Другой шрифт с таким же именем файла остаётся на месте.
    pub fn take(
        &self,
        file: &Path,
        bytes: Vec<u8>,
        fonts: &Fonts,
    ) -> Result<AddedFont, ShelfError> {
        let families = fonts.import(bytes.clone()).map_err(ShelfError::WrongFile)?;
        let name = file.file_name().map(Path::new).unwrap_or(file);
        let kept = self.folder.as_ref().map(|folder| {
            personal_file::keep_file(folder, name, &bytes, IfTaken::AddNumber)?
                .ok_or_else(|| std::io::ErrorKind::AlreadyExists.into())
        });
        let (kept, unsaved) = match kept.transpose() {
            Ok(kept) => (kept, None),
            Err(error) => (None, Some(error)),
        };
        Ok(AddedFont {
            families,
            kept,
            unsaved,
        })
    }
}

/// Файл в папке шрифтов.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelvedFont {
    /// Имя файла вместе с расширением.
    pub file: String,
    /// Пусто — это не шрифт.
    pub families: Vec<String>,
    stamp: Option<FileStamp>,
}

impl ShelvedFont {
    /// То, по чему видно, что файл стал другим.
    pub fn print(&self) -> String {
        format!("{:?} {:?}", self.families, self.stamp)
    }
}

/// Папка шрифтов между обходами. Шрифт, который положил соседний редактор, служба или рука, становится виден и здесь.
#[derive(Default)]
pub struct FontFolder {
    known: BTreeMap<String, ShelvedFont>,
    /// Приметы файлов, которые при прошлом взгляде ещё писали.
    unsettled: BTreeMap<String, FileStamp>,
    /// Что положили мы сами: шрифт уже в каталоге, и ждать, пока файл успокоится, незачем.
    ours: BTreeMap<String, FileStamp>,
    has_looked: bool,
}

impl FontFolder {
    /// Застал ли прошлый взгляд шрифт, которого ещё не дописали.
    pub fn is_restless(&self) -> bool {
        !self.unsettled.is_empty()
    }

    /// Обходит папку один раз. Новые шрифты достаются `fonts`. `None` — всё по-прежнему.
    pub fn look(
        &mut self,
        folder: &Path,
        fonts: &Fonts,
    ) -> std::io::Result<Option<Vec<ShelvedFont>>> {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries.collect::<Result<Vec<_>, _>>()?,
            // Её заведёт первый шрифт.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let mut before = std::mem::take(&mut self.known);
        let former: Vec<_> = before.values().cloned().collect();
        let mut unsettled = BTreeMap::new();
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            // Скрытое — служебное: замок полки или черновик.
            let facts = std::fs::metadata(&path).ok();
            let Some(facts) = facts.filter(|facts| facts.is_file() && !name.starts_with('.'))
            else {
                continue;
            };
            let stamp = FileStamp::of(&facts);
            let known = before.remove(&name);
            if let Some(known) = known.filter(|known| known.stamp == Some(stamp)) {
                self.known.insert(name, known);
                continue;
            }
            // Половина шрифта — не шрифт: ждут, пока файл перестанет меняться. При первом взгляде ждать незачем.
            let is_ours = self.ours.remove(&name) == Some(stamp);
            if self.has_looked && !is_ours && self.unsettled.get(&name) != Some(&stamp) {
                unsettled.insert(name, stamp);
                continue;
            }
            let bytes = match read_font(&path) {
                Ok(bytes) => bytes,
                // Слишком велик для шрифта: в списке он виден, а читать его незачем.
                Err(error) if error.kind() == std::io::ErrorKind::FileTooLarge => Vec::new(),
                Err(error) => return Err(error),
            };
            let families = families_in(bytes.clone());
            // То, что лежало при запуске, общий каталог взял сам. Новый файл бывает и другим начертанием знакомого семейства.
            let is_missing = families.iter().any(|family| !fonts.has_family(family));
            if !families.is_empty()
                && !is_ours
                && (self.has_looked || is_missing)
                && let Err(error) = fonts.import(bytes)
            {
                eprintln!("Шрифт {}: {error}", path.display());
            }
            let font = ShelvedFont {
                file: name.clone(),
                families,
                stamp: Some(stamp),
            };
            self.known.insert(name, font);
        }
        self.unsettled = unsettled;
        let now: Vec<_> = self.known.values().cloned().collect();
        let is_news = !std::mem::replace(&mut self.has_looked, true) || now != former;
        Ok(is_news.then_some(now))
    }

    /// Файл только что записали мы сами, и шрифт из него уже в каталоге.
    pub fn trust(&mut self, path: &Path) {
        if let (Some(name), Some(stamp)) = (path.file_name(), FileStamp::at(path)) {
            let name = name.to_string_lossy().into_owned();
            self.ours.insert(name, stamp);
        }
    }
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

    /// Шрифт, который положил сосед, работает и здесь, но только когда файл дописан.
    #[test]
    fn a_font_put_by_another_editor_is_found_when_it_is_whole() {
        let folder = TempDir::new("font-folder");
        let place = folder.file("fonts");
        let fonts = Fonts::new();
        let mut watched = FontFolder::default();
        let mut look = || {
            let told = watched.look(&place, &fonts).unwrap();
            (told, watched.is_restless())
        };
        let settled = |told| (told, false);
        // Застали посреди записи: говорить не о чем, а вернуться надо скоро.
        let being_written = (None, true);
        assert_eq!(
            look(),
            settled(Some(Vec::new())),
            "первый взгляд рассказывает и о пустой"
        );
        std::fs::create_dir(&place).unwrap();
        std::fs::write(place.join(".shelf.lock"), b"").unwrap();
        std::fs::write(place.join("mono.ttf"), &MONO[..MONO.len() / 2]).unwrap();
        assert_eq!(look(), being_written);
        std::fs::write(place.join("mono.ttf"), MONO).unwrap();
        assert_eq!(look(), being_written, "ещё пишут");
        let (found, is_restless) = look();
        let found = found.unwrap();
        assert!(!is_restless && found.len() == 1);
        assert!(fonts.has_family(&found[0].families[0]));
        assert_eq!(look(), settled(None), "второй раз о том же не говорят");
        std::fs::remove_file(place.join("mono.ttf")).unwrap();
        assert_eq!(look(), settled(Some(Vec::new())));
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
        assert!(!folder.file("fonts").exists());
    }
}
