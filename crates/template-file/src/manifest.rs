//! Опись: что лежит в файле шаблона.
use crate::print::Print;
use serde::{Deserialize, Serialize};

/// По этому имени файл узнают. Не настройка: другое имя — другой формат.
pub(crate) const FORMAT: &str = "fasticreator-template";
/// Так подписывались шаблоны, пока программа называлась Fasticut.
pub(crate) const FORMER_FORMAT: &str = "fasticut-template";
/// Растёт, когда прежняя программа не поняла бы новый файл.
pub(crate) const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub(crate) format: String,
    pub(crate) version: u32,
    /// Номер шаблона: один у всех его изданий.
    pub key: String,
    /// Издание: у другого содержимого другое.
    pub edition: String,
    #[serde(default)]
    pub media: Vec<AttachedFile>,
    #[serde(default)]
    pub fonts: Vec<AttachedFont>,
}

impl Manifest {
    pub fn new(key: String, edition: String) -> Self {
        Self {
            format: FORMAT.to_owned(),
            version: VERSION,
            key,
            edition,
            media: Vec::new(),
            fonts: Vec::new(),
        }
    }
}

/// Шрифт, которым набраны буквы шаблона.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachedFont {
    pub family: String,
    /// Пусто — шрифт не приложен: автор шрифта запретил его раздавать.
    #[serde(default)]
    pub files: Vec<AttachedFile>,
}

/// Папка архива.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    Media,
    Fonts,
}

impl Folder {
    const fn name(self) -> &'static str {
        match self {
            Self::Media => "media",
            Self::Fonts => "fonts",
        }
    }
}

/// Имя приложенного файла: отпечаток содержимого и расширение. Ничем, кроме имени файла, оно быть не может:
/// ни папок, ни точек в начале в нём нет.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AttachedFile(String);

#[derive(Debug, thiserror::Error)]
#[error("“{0}” is not a name of an attached file")]
pub struct NotAFileName(String);

/// Самое длинное расширение, какое бывает у картинок, видео и шрифтов, с запасом.
const LONGEST_EXTENSION: usize = 8;
const PRINT_LETTERS: usize = 64;

impl AttachedFile {
    /// `extension` — расширение исходного файла. Странное заменяется на `bin`: движок узнаёт файл по
    /// содержимому.
    pub fn new(print: Print, extension: &str) -> Self {
        let extension = extension.to_ascii_lowercase();
        let extension = if is_extension(&extension) {
            extension
        } else {
            "bin".to_owned()
        };
        Self(format!("{print}.{extension}"))
    }

    pub fn name(&self) -> &str {
        &self.0
    }

    pub(crate) fn print(&self) -> &str {
        &self.0[..PRINT_LETTERS]
    }

    pub(crate) fn place(&self, folder: Folder) -> String {
        format!("{}/{}", folder.name(), self.0)
    }
}

fn is_extension(text: &str) -> bool {
    (1..=LONGEST_EXTENSION).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

impl TryFrom<String> for AttachedFile {
    type Error = NotAFileName;

    fn try_from(name: String) -> Result<Self, NotAFileName> {
        let is_hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
        let is_known = name.split_once('.').is_some_and(|(print, extension)| {
            print.len() == PRINT_LETTERS && print.bytes().all(is_hex) && is_extension(extension)
        });
        if is_known {
            Ok(Self(name))
        } else {
            Err(NotAFileName(name.chars().take(80).collect()))
        }
    }
}

impl From<AttachedFile> for String {
    fn from(file: AttachedFile) -> Self {
        file.0
    }
}
