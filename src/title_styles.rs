//! Свои стили титров: виды, которые пользователь сохранил, чтобы надевать на другие титры.
//!
//! Они лежат рядом с настройками рабочего места и видны во всех проектах. Файл, который не
//! удалось прочитать, никогда не перезаписывается: в нём могут быть чужие труды.
use crate::{
    atomic_file,
    model::text::{TextTemplate, ready_templates},
    project_file::{
        schema::TextStyleFile,
        text::{TextDesignFile, TextMotionFile},
        text::{basic_file, design_file, motion_file, motion_of, style_of},
    },
};
use serde::{Deserialize, Serialize};
use std::{io::ErrorKind, path::PathBuf, sync::LazyLock};

const FILE_NAME: &str = "title-styles.json";

#[derive(Debug, Serialize, Deserialize)]
struct StylesFile {
    styles: Vec<StyleFile>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StyleFile {
    name: String,
    text: TextStyleFile,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    design: Option<TextDesignFile>,
    #[serde(default)]
    motion: TextMotionFile,
}

/// Готовые стили не меняются, пока открыт редактор.
static READY: LazyLock<Vec<TextTemplate>> = LazyLock::new(ready_templates);

/// Стиль по его месту в списке: так его несёт плитка библиотеки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StylePlace {
    Saved(usize),
    Ready(usize),
}

/// Почему свой стиль не сохранился.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StyleError {
    NoName,
    /// Прежний файл не прочитан: запись поверх него стёрла бы всё, что в нём было.
    Unreadable(PathBuf),
    NotWritten(String),
}

/// Сохранённые стили и место, где они лежат.
#[derive(Debug, Clone, Default)]
pub struct TitleStyles {
    /// `None` — хранить негде: стили живут до закрытия окна.
    path: Option<PathBuf>,
    saved: Vec<TextTemplate>,
    unreadable: bool,
}

impl TitleStyles {
    /// Читает стили из папки настроек.
    pub fn load(folder: Option<PathBuf>) -> Self {
        let path = folder.map(|folder| folder.join(FILE_NAME));
        let read = path.as_ref().map_or(Ok(Vec::new()), |path| {
            match std::fs::read(path) {
                Ok(bytes) => decode(&bytes),
                // Ещё ни одного стиля не сохраняли.
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
                Err(error) => Err(error.to_string()),
            }
        });
        let unreadable = read.is_err();
        let saved = read.unwrap_or_else(|error| {
            eprintln!("Стили титров: {error}");
            Vec::new()
        });
        Self {
            path,
            saved,
            unreadable,
        }
    }

    /// Все стили: сначала свои, потом готовые.
    pub fn all(&self) -> impl Iterator<Item = (StylePlace, &TextTemplate)> {
        let saved = self.saved.iter().enumerate();
        let ready = READY.iter().enumerate();
        let saved = saved.map(|(at, template)| (StylePlace::Saved(at), template));
        saved.chain(ready.map(|(at, template)| (StylePlace::Ready(at), template)))
    }

    /// `None` — стиль успели удалить.
    pub fn get(&self, place: StylePlace) -> Option<&TextTemplate> {
        match place {
            StylePlace::Saved(at) => self.saved.get(at),
            StylePlace::Ready(at) => READY.get(at),
        }
    }

    #[cfg(test)]
    pub fn saved(&self) -> &[TextTemplate] {
        &self.saved
    }

    /// Сохраняет стиль. Прежний с тем же именем заменяется.
    pub fn save(&mut self, template: TextTemplate) -> Result<(), StyleError> {
        let name = template.name.trim().to_owned();
        if name.is_empty() {
            return Err(StyleError::NoName);
        }
        let template = TextTemplate { name, ..template };
        let mut next = self.saved.clone();
        match next.iter_mut().find(|saved| saved.name == template.name) {
            Some(same) => *same = template,
            None => next.push(template),
        }
        self.replace(next)
    }

    pub fn forget(&mut self, name: &str) -> Result<(), StyleError> {
        let mut next = self.saved.clone();
        next.retain(|saved| saved.name != name);
        self.replace(next)
    }

    /// Сначала диск, потом память: окно не показывает того, что не сохранилось.
    fn replace(&mut self, next: Vec<TextTemplate>) -> Result<(), StyleError> {
        if let Some(path) = &self.path {
            if self.unreadable {
                return Err(StyleError::Unreadable(path.clone()));
            }
            let written = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| atomic_file::replace(path, &encode(&next)?));
            written.map_err(|error| StyleError::NotWritten(error.to_string()))?;
        }
        self.saved = next;
        Ok(())
    }
}

fn encode(styles: &[TextTemplate]) -> std::io::Result<Vec<u8>> {
    let styles = styles.iter().map(|template| StyleFile {
        name: template.name.clone(),
        text: basic_file(&template.style),
        design: design_file(&template.style),
        motion: motion_file(&template.motion),
    });
    let file = StylesFile {
        styles: styles.collect(),
    };
    Ok(serde_json::to_vec_pretty(&file)?)
}

fn decode(bytes: &[u8]) -> Result<Vec<TextTemplate>, String> {
    let file: StylesFile = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    file.styles
        .into_iter()
        .map(|style| {
            Ok(TextTemplate {
                style: style_of(&style.text, style.design.as_ref())
                    .map_err(|error| format!("{error:?}"))?,
                motion: motion_of(&style.motion).map_err(|error| format!("{error:?}"))?,
                name: style.name,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn saved_styles_come_back_exactly_and_a_name_is_used_once() {
        let folder = TempDir::new("title-styles");
        let place = Some(folder.path().join("new-folder"));
        let mut styles = TitleStyles::load(place.clone());
        for template in ready_templates() {
            styles.save(template).unwrap();
        }
        let mut other = ready_templates().remove(1);
        other.name = " Plain ".to_owned();
        styles.save(other.clone()).unwrap();
        styles.forget("Neon").unwrap();
        let read = TitleStyles::load(place);
        assert_eq!(read.saved(), styles.saved());
        assert_eq!(read.saved().len(), ready_templates().len() - 1);
        assert_eq!(read.saved()[0].style, other.style, "имя без пробелов то же");
    }

    #[test]
    fn a_broken_file_is_reported_and_never_overwritten() {
        let folder = TempDir::new("title-styles-broken");
        let file = folder.path().join(FILE_NAME);
        std::fs::write(&file, b"{ not a style").unwrap();
        let mut styles = TitleStyles::load(Some(folder.path().to_path_buf()));
        let refused = styles.save(ready_templates().remove(0));
        assert!(matches!(refused, Err(StyleError::Unreadable(_))));
        assert!(styles.saved().is_empty());
        assert_eq!(std::fs::read(&file).unwrap(), b"{ not a style");
    }

    #[test]
    fn a_style_without_a_name_is_refused() {
        let mut styles = TitleStyles::default();
        let nameless = TextTemplate {
            name: "  ".to_owned(),
            ..ready_templates().remove(0)
        };
        assert!(matches!(styles.save(nameless), Err(StyleError::NoName)));
    }
}
