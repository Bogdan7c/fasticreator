//! Речь файлов монтажа текстом.
//!
//! Запись делится на участки примерно по две минуты; граница участка сдвинута в ближайшую
//! паузу, поэтому слова не рвутся. Текст участка принадлежит файлу, а не клипу: разрезы и
//! перестановки ничего не пересчитывают. Готовый участок лежит на диске, следующий запуск берёт
//! его оттуда.
mod section;
mod shelf;
mod worker;

pub use worker::{SpeechProgress, Transcriber};

use crate::time::MediaTime;
use section::Section;
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
};

/// Меняется вместе с разметкой участков и правилами распознавания: по ней видно, что текст на
/// диске устарел.
const VERSION: u32 = 1;

/// Фраза и её место в файле.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spoken {
    pub start: MediaTime,
    pub end: MediaTime,
    pub text: String,
    /// Короткое имя языка: `ru`.
    pub language: String,
    /// Модель гадала: текст стоит проверить.
    pub is_doubtful: bool,
}

/// Чем распознавать и где хранить тексты.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listener {
    /// Имя модели: тексты разных моделей не смешиваются.
    pub model: String,
    /// Папка с её файлами.
    pub files: PathBuf,
    /// Папка для готовых текстов.
    pub shelf: PathBuf,
}

/// Отрезок файла, речь в котором нужна текстом.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechNeed {
    pub source: PathBuf,
    pub start: MediaTime,
    pub end: MediaTime,
    /// Место файла, ближайшее к курсору: с него начнут.
    pub focus: MediaTime,
}

/// Что уже услышано. Копия дешёвая.
#[derive(Clone, Debug, Default)]
pub struct Transcripts(Arc<HashMap<PathBuf, BTreeMap<Section, Vec<Spoken>>>>);

impl Transcripts {
    /// Фразы файла по порядку.
    pub fn of(&self, source: &Path) -> impl Iterator<Item = &Spoken> {
        let sections = self.0.get(source).into_iter().flatten();
        sections.flat_map(|(_, spoken)| spoken)
    }

    fn put(&mut self, source: &Path, section: Section, spoken: Vec<Spoken>) {
        let files = Arc::make_mut(&mut self.0);
        let sections = files.entry(source.to_owned()).or_default();
        sections.insert(section, spoken);
    }
}

#[cfg(test)]
mod tests;
