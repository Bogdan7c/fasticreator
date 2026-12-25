//! Свои шаблоны на диске: папка с файлами, чтение, запись и то, что из них распаковано.
//!
//! - [`folder`] — поток, который следит за папкой и выполняет долгую запись;
//! - [`opening`] — из файла в проект из одного клипа;
//! - [`packing`] — из такого проекта в файл;
//! - [`store`] — распакованные картинки. Проекты ссылаются на них, поэтому шаблон можно удалить, а картинка
//!   в монтаже останется.
mod folder;
mod opening;
mod packing;
mod store;
#[cfg(test)]
mod tests;

pub(crate) use folder::{Shelf, ShelfNews, ShelfOrder};
pub(crate) use packing::{PackError, TemplateDraft};

use crate::model::project::{Project, TemplateMark};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Расширение файла шаблона. Не настройка: по нему файл узнают при вставке.
pub(crate) const EXTENSION: &str = "fcuttemplate";

/// Сюда уходят убранные шаблоны: стереть файл человек может и сам, а вернуть стёртый — нет.
const REMOVED_FOLDER: &str = "Removed";

/// Плитка шаблона. Число сделано из пути файла: у двух копий одного шаблона плитки свои.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TemplateKey(u64);

impl TemplateKey {
    fn of(path: &Path) -> Self {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        path.hash(&mut hasher);
        Self(hasher.finish())
    }

    #[cfg(test)]
    pub(crate) const fn for_test(number: u64) -> Self {
        Self(number)
    }
}

/// Прочитанный шаблон.
#[derive(Debug)]
pub(crate) struct Template {
    pub(crate) mark: TemplateMark,
    /// Монтаж из одного клипа; файлы в нём уже настоящие.
    pub(crate) project: Project,
    /// Тот же монтаж, как он записан: его читают заново, когда шаблон вставляют под новыми номерами.
    bytes: Vec<u8>,
    /// Имя приложенного файла и где он распакован.
    files: HashMap<String, PathBuf>,
    /// Шрифты, которых на этом компьютере нет, а приложить их было нельзя.
    pub(crate) missing_fonts: Vec<String>,
}

/// Файл в папке шаблонов: сам шаблон или почему его не прочесть.
#[derive(Debug, Clone)]
pub(crate) struct ShelvedTemplate {
    pub(crate) key: TemplateKey,
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) content: Result<Arc<Template>, String>,
}

impl ShelvedTemplate {
    /// Что человеку стоит знать до того, как он поставит шаблон.
    pub(crate) fn trouble(&self) -> Option<String> {
        let template = match &self.content {
            Ok(template) => template,
            Err(problem) => return Some(format!("It cannot be used: {problem}.")),
        };
        let fonts = &template.missing_fonts;
        (!fonts.is_empty()).then(|| {
            format!(
                "Fonts missing on this computer: {}. Their license does not let a template carry them.",
                fonts.join(", ")
            )
        })
    }
}

/// Где лежат шаблоны и сколько места им отдано.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShelfPlaces {
    pub(crate) templates: PathBuf,
    /// Распакованные картинки.
    pub(crate) files: PathBuf,
    /// Папка добавленных шрифтов. `None` — хранить негде, шрифт живёт до закрытия программы.
    pub(crate) fonts: Option<PathBuf>,
    /// Самый большой шаблон, в байтах.
    pub(crate) most_bytes: u64,
}

/// Имя файла из имени графики: такое, что его примет любая система.
fn file_name(name: &str) -> String {
    /// Длиннее имена не принимают файловые системы; запас оставлен расширению и номеру.
    const MOST_BYTES: usize = 180;
    let is_awkward = |sign: char| sign.is_control() || r#"/\:*?"<>|"#.contains(sign);
    let mut clean: String = name
        .chars()
        .map(|sign| if is_awkward(sign) { ' ' } else { sign })
        .collect();
    while clean.len() > MOST_BYTES {
        clean.pop();
    }
    let clean = clean.trim_matches(|sign: char| sign.is_whitespace() || sign == '.');
    if clean.is_empty() {
        "Template".to_owned()
    } else {
        clean.to_owned()
    }
}

/// Свободное место для файла `name` в папке `folder`: занятое имя получает номер.
fn free_place(folder: &Path, name: &str) -> PathBuf {
    let name = file_name(name);
    let numbered = (2_u32..).map(|number| format!("{name} {number}"));
    let mut names = std::iter::once(name.clone()).chain(numbered);
    let place = |name: String| folder.join(format!("{name}.{EXTENSION}"));
    names
        .by_ref()
        .map(place)
        .find(|place| !place.exists())
        .unwrap_or_else(|| folder.join(format!("{name}.{EXTENSION}")))
}

/// Шаблон ли это, судя по имени файла.
pub(crate) fn is_template(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.is_some_and(|own| own.eq_ignore_ascii_case(EXTENSION))
}
