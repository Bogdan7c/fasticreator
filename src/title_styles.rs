//! Свои стили титров: виды, которые пользователь сохранил, чтобы надевать на другие титры.
//!
//! Они лежат рядом с настройками рабочего места и видны во всех проектах. Здесь — как стиль записан и какие из них видит окно, а
//! меняет файл один хозяин полок: [`crate::shelves`].
use crate::{
    model::{
        motion::MotionKind,
        text::{TextStyle, TextTemplate, ready_templates},
    },
    project_file::pieces::{
        MotionKindFile, TextDesignFile, TextStyleFile, basic_file, design_file, style_motions_file,
        style_motions_of, style_of,
    },
};
use operations::value_of;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    hash::{DefaultHasher, Hash as _, Hasher as _},
    sync::{Arc, LazyLock},
};

#[derive(Debug, Deserialize)]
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

/// Стиль, который несёт плитка библиотеки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StylePlace {
    /// Свой узнают по имени, а не по месту в списке: пока плитку несут, полку может поменять соседняя программа.
    Saved(StyleKey),
    Ready(usize),
}

/// Отпечаток имени своего стиля.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StyleKey(u64);

impl StyleKey {
    fn of(name: &str) -> Self {
        let mut hasher = DefaultHasher::new();
        name.hash(&mut hasher);
        Self(hasher.finish())
    }
}

/// Снимок полки вместе с готовыми стилями. Копия стоит указателя.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TitleStyles {
    saved: Arc<[TextTemplate]>,
}

impl TitleStyles {
    /// Все стили: сначала свои, потом готовые.
    pub fn all(&self) -> impl Iterator<Item = (StylePlace, &TextTemplate)> {
        let place = |template: &TextTemplate| StylePlace::Saved(StyleKey::of(&template.name));
        let saved = self.saved.iter();
        let saved = saved.map(move |template| (place(template), template));
        let ready = READY.iter().enumerate();
        saved.chain(ready.map(|(at, template)| (StylePlace::Ready(at), template)))
    }

    /// `None` — стиль успели удалить.
    pub fn get(&self, place: StylePlace) -> Option<&TextTemplate> {
        match place {
            StylePlace::Saved(key) => {
                let mut saved = self.saved.iter();
                saved.find(|template| StyleKey::of(&template.name) == key)
            }
            StylePlace::Ready(at) => READY.get(at),
        }
    }

    pub fn saved(&self) -> &[TextTemplate] {
        &self.saved
    }
}

/// Читает файл полки. Ошибка — словами разбора: хоть одна негодная запись, и файл не принят целиком.
pub fn parse(file: &Value) -> Result<TitleStyles, String> {
    let file = StylesFile::deserialize(file).map_err(|error| error.to_string())?;
    let styles = file.styles.into_iter().map(|style| {
        Ok(TextTemplate {
            style: style_of(&style.text, style.design.as_ref())
                .map_err(|error| format!("{error:?}"))?,
            motions: style_motions_of(&style.motions).map_err(|error| format!("{error:?}"))?,
            name: style.name,
        })
    });
    let saved = styles.collect::<Result<_, String>>()?;
    Ok(TitleStyles { saved })
}

/// Стиль, каким он ложится в файл.
pub fn record(name: &str, style: &TextStyle, motions: &[MotionKind]) -> Value {
    value_of(&StyleFile {
        name: name.to_owned(),
        text: basic_file(style),
        design: design_file(style),
        motions: style_motions_file(motions),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_style_comes_back_exactly() {
        let ready = ready_templates();
        let records = ready.iter();
        let records = records.map(|own| record(&own.name, &own.style, &own.motions));
        let file = json!({ "styles": records.collect::<Vec<_>>() });
        assert_eq!(parse(&file).unwrap().saved(), ready);
    }

    /// Плитку несут, а список под ней сменился: достаётся тот же стиль, а не сосед, вставший на его место.
    #[test]
    fn a_tile_means_the_same_style_after_the_shelf_has_changed() {
        let shelf = |names: &[usize]| {
            let ready = ready_templates();
            let own = names.iter().map(|at| ready[*at].clone());
            TitleStyles {
                saved: own.collect(),
            }
        };
        let before = shelf(&[0, 1, 2]);
        let (place, carried) = before.all().nth(1).unwrap();
        assert_eq!(shelf(&[1, 2]).get(place), Some(carried));
        assert_eq!(shelf(&[2, 0]).get(place), None);
    }
}
