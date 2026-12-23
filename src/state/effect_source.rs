//! Файлы эффекта, открытые для просмотра.
use effect_catalog::EffectFiles;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectSource {
    pub title: String,
    /// Имена и тексты: сначала описание, потом шейдеры.
    pub files: Vec<(String, String)>,
    /// Какой файл открыт.
    pub shown: usize,
}

impl EffectSource {
    pub fn new(title: &str, files: &EffectFiles) -> Self {
        let description = ("effect.toml".to_owned(), files.description.clone());
        let shaders = files.shaders.iter();
        let shaders = shaders.map(|(name, text)| (name.clone(), text.as_ref().to_owned()));
        Self {
            title: title.to_owned(),
            files: std::iter::once(description).chain(shaders).collect(),
            shown: 0,
        }
    }

    pub fn shown_text(&self) -> &str {
        self.files.get(self.shown).map_or("", |(_, text)| text)
    }
}
