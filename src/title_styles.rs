//! Свои стили титров: виды, которые пользователь сохранил, чтобы надевать на другие титры.
//!
//! Они лежат рядом с настройками рабочего места и видны во всех проектах.
use crate::{
    model::text::{TextTemplate, ready_templates},
    personal_file::{KeepError, PersonalFile},
    project_file::{
        motions::{MotionKindFile, style_motions_file, style_motions_of},
        schema::TextStyleFile,
        text::{TextDesignFile, basic_file, design_file, style_of},
    },
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::LazyLock};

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
    motions: Vec<MotionKindFile>,
}

/// Готовые стили не меняются, пока открыт редактор.
static READY: LazyLock<Vec<TextTemplate>> = LazyLock::new(ready_templates);

/// Стиль по его месту в списке: так его несёт плитка библиотеки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StylePlace {
    Saved(usize),
    Ready(usize),
}

/// Сохранённые стили и место, где они лежат.
#[derive(Debug, Clone, Default)]
pub struct TitleStyles {
    file: PersonalFile,
    saved: Vec<TextTemplate>,
}

impl TitleStyles {
    /// Читает стили из папки настроек.
    pub fn load(folder: Option<PathBuf>) -> Self {
        let (file, saved) = PersonalFile::open(folder, FILE_NAME, decode);
        Self {
            file,
            saved: saved.unwrap_or_default(),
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
    pub fn save(&mut self, template: TextTemplate) -> Result<(), KeepError> {
        let name = template.name.trim().to_owned();
        if name.is_empty() {
            return Err(KeepError::NoName);
        }
        let template = TextTemplate { name, ..template };
        let mut next = self.saved.clone();
        match next.iter_mut().find(|saved| saved.name == template.name) {
            Some(same) => *same = template,
            None => next.push(template),
        }
        self.replace(next)
    }

    pub fn forget(&mut self, name: &str) -> Result<(), KeepError> {
        let mut next = self.saved.clone();
        next.retain(|saved| saved.name != name);
        self.replace(next)
    }

    /// Сначала диск, потом память: окно не показывает того, что не сохранилось.
    fn replace(&mut self, next: Vec<TextTemplate>) -> Result<(), KeepError> {
        self.file.write(&encode(&next))?;
        self.saved = next;
        Ok(())
    }
}

fn encode(styles: &[TextTemplate]) -> StylesFile {
    let styles = styles.iter().map(|template| StyleFile {
        name: template.name.clone(),
        text: basic_file(&template.style),
        design: design_file(&template.style),
        motions: style_motions_file(&template.motions),
    });
    StylesFile {
        styles: styles.collect(),
    }
}

fn decode(file: StylesFile) -> Result<Vec<TextTemplate>, String> {
    file.styles
        .into_iter()
        .map(|style| {
            Ok(TextTemplate {
                style: style_of(&style.text, style.design.as_ref())
                    .map_err(|error| format!("{error:?}"))?,
                motions: style_motions_of(&style.motions).map_err(|error| format!("{error:?}"))?,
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
        assert!(matches!(refused, Err(KeepError::Unreadable(_))));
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
        assert!(matches!(styles.save(nameless), Err(KeepError::NoName)));
    }
}
