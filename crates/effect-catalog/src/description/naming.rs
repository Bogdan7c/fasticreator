//! Новое имя для копии эффекта. Меняются только два значения: остальной текст, порядок и
//! пояснения автора остаются как были.
use super::{Place, Problem, error::DescriptionError};
use crate::{EffectFiles, Id};
use serde::Deserialize;
use toml::{Spanned, Value};

/// Длиннее название не прочитает [`crate::Effect::from_files`].
const MAX_NAME: usize = super::MAX_NAME;

#[derive(Deserialize)]
struct Names {
    id: Spanned<String>,
    name: Spanned<String>,
}

impl EffectFiles {
    /// Тот же эффект под именем `id` и с названием `name`; слишком длинное обрезается.
    pub fn renamed(&self, id: Id, name: &str) -> Result<Self, DescriptionError> {
        let names: Names = toml::from_str(&self.description).map_err(|error| {
            let problem = Problem::Syntax(error.message().to_owned());
            DescriptionError::new(Place::File, problem)
        })?;
        let name: String = name.chars().take(MAX_NAME).collect();
        let mut changes = [
            (names.id.span(), id.as_str().to_owned()),
            (names.name.span(), name),
        ];
        // С конца: правка не сдвигает место той, что стоит раньше.
        changes.sort_by_key(|(place, _)| std::cmp::Reverse(place.start));
        let mut description = self.description.clone();
        for (place, text) in changes {
            description.replace_range(place, &Value::String(text).to_string());
        }
        Ok(Self {
            description,
            shaders: self.shaders.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Effect, Id, built_in};

    #[test]
    fn a_copy_differs_only_in_its_names() {
        let original = built_in::gaussian_blur();
        let id = Id::new("gaussian_blur-copy").unwrap();
        let files = original.files().renamed(id, "Мой \"blur\"").unwrap();
        let copy = Effect::from_files(files.clone()).unwrap();
        assert_eq!((copy.id(), copy.name()), (id, "Мой \"blur\""));
        assert_eq!(copy.knobs(), original.knobs());
        assert_eq!(files.shaders, original.files().shaders);
        let lines = |text: &str| text.lines().count();
        let before = &original.files().description;
        assert_eq!(lines(&files.description), lines(before));

        let long = files.renamed(id, &"я".repeat(200)).unwrap();
        assert_eq!(Effect::from_files(long).unwrap().name().chars().count(), 48);
    }
}
