//! Какие модели можно скачать.
use serde::Deserialize;

/// Модель: набор файлов, которые нужны только вместе.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    /// Имя папки на диске и в настройках. Не меняется никогда.
    pub id: String,
    pub name: String,
    /// Чем она хороша, в двух словах.
    pub about: String,
    pub license: String,
    pub terms: Terms,
    pub files: Vec<RemoteFile>,
}

/// Что лицензия весов разрешает делать с готовым видео.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Terms {
    /// Что угодно, в том числе зарабатывать.
    AnyUse,
    /// Зарабатывать нельзя. Такую модель программа сама не предлагает: её выбирает человек, и рядом стоит
    /// предупреждение.
    NonCommercial,
}

impl Model {
    /// Сколько байт занимает вся модель.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.bytes).sum()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteFile {
    pub name: String,
    pub url: String,
    pub bytes: u64,
    /// Шестнадцатеричная запись строчными буквами.
    pub sha256: String,
}

/// Все известные модели по назначению.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    /// Распознавание речи. Первая предлагается сразу.
    pub speech: Vec<Model>,
    /// Места слов в звуке. Одна на все модели распознавания.
    pub words: Model,
    /// Слежение за предметом. Первая предлагается сразу.
    pub tracking: Vec<Model>,
    /// Поверхности кадра. Первая предлагается сразу.
    pub surfaces: Vec<Model>,
    /// Мягкий край вырезанного предмета. Первая предлагается сразу.
    pub matting: Vec<Model>,
}

/// Для чего модель.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Speech,
    Words,
    Tracking,
    Surfaces,
    Matting,
}

impl Catalogue {
    /// Все модели подряд. Первая для своего дела — та, что предлагается сразу.
    pub fn all(&self) -> impl Iterator<Item = (Purpose, &Model)> {
        let words = std::slice::from_ref(&self.words);
        let all = [
            (Purpose::Speech, &self.speech[..]),
            (Purpose::Words, words),
            (Purpose::Tracking, &self.tracking),
            (Purpose::Surfaces, &self.surfaces),
            (Purpose::Matting, &self.matting),
        ];
        all.into_iter()
            .flat_map(|(purpose, models)| models.iter().map(move |model| (purpose, model)))
    }

    /// Каталог, с которым собрана программа.
    pub fn built_in() -> Result<Self, toml::de::Error> {
        toml::from_str(include_str!("catalogue.toml"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_model_can_be_fetched_and_checked() {
        let catalogue = Catalogue::built_in().unwrap();
        let models = || catalogue.all().map(|(_, model)| model);
        let ids: HashSet<_> = models().map(|model| &model.id).collect();
        assert_eq!(ids.len(), models().count(), "у каждой своя папка");
        assert_eq!(catalogue.speech[0].id, "whisper-large-v3");
        assert_eq!(catalogue.tracking[0].id, "edgetam");
        assert_eq!(catalogue.surfaces[0].id, "da3-base");
        // То, что предлагается сразу, не должно мешать человеку зарабатывать на своём видео.
        let offered = [
            &catalogue.speech,
            &catalogue.tracking,
            &catalogue.surfaces,
            &catalogue.matting,
        ];
        let offered = offered.into_iter().map(|models| &models[0]);
        for model in offered.chain([&catalogue.words]) {
            assert_eq!(model.terms, Terms::AnyUse, "{}", model.id);
        }
        // Пометка не должна спорить с названием лицензии.
        for model in models() {
            let is_closed = model.license.contains("-NC");
            assert_eq!(
                model.terms == Terms::NonCommercial,
                is_closed,
                "{}",
                model.id
            );
        }
        let is_plain =
            |name: &str| !name.is_empty() && !name.contains(['/', '\\']) && !name.starts_with('.');
        for model in models() {
            assert!(is_plain(&model.id));
            assert!(!model.files.is_empty());
            for file in &model.files {
                assert!(is_plain(&file.name), "{}", file.name);
                assert!(file.url.starts_with("https://"), "{}", file.url);
                // Ветка в адресе однажды показала бы другой файл.
                assert!(!file.url.contains("/main/"), "{}", file.url);
                assert_eq!(file.sha256.len(), 64);
                assert!(
                    file.sha256
                        .bytes()
                        .all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'))
                );
                assert!(file.bytes > 0);
            }
        }
    }
}
