//! Речь файлов монтажа текстом.
//!
//! Запись делится на участки примерно по две минуты; граница участка сдвинута в ближайшую
//! паузу, поэтому слова не рвутся. Текст участка принадлежит файлу, а не клипу: разрезы и
//! перестановки ничего не пересчитывают. Готовый участок лежит на диске, следующий запуск берёт
//! его оттуда.
mod section;
mod shelf;
mod worker;

pub use worker::{HeardSpeech, Hearing, ListeningMeans, ListeningTurn, Sign, SpeechProgress};

use crate::time::{MediaRange, MediaTime};
use section::Section;
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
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
    /// Слова по порядку. `None`: их ещё не искали. Пустой список: искали и не нашли.
    pub words: Option<Vec<SpokenWord>>,
    /// Запинки, «эээ» и «ммм», после слов этой фразы. В тексте их нет. `None`: их ещё не искали.
    pub hums: Option<Vec<MediaRange>>,
}

/// Слово фразы и его место в файле.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpokenWord {
    pub start: MediaTime,
    pub end: MediaTime,
    /// Какие байты текста фразы оно занимает, вместе со знаками препинания.
    pub text: Range<usize>,
}

impl Spoken {
    fn middle(&self) -> MediaTime {
        MediaTime::from_ticks(self.start.ticks().midpoint(self.end.ticks()))
    }

    /// Узнали ли о фразе всё, что можно: где её слова и где запинки.
    const fn is_studied(&self) -> bool {
        self.words.is_some() && self.hums.is_some()
    }
}

/// Чем распознавать и где хранить тексты.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listener {
    /// Имя модели: тексты разных моделей не смешиваются.
    pub model: String,
    /// Папка с её файлами.
    pub files: PathBuf,
    /// Папка модели, которая находит слова. `None`: её нет, у фраз слов не будет.
    pub words: Option<PathBuf>,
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

/// Насколько далеко идти за текстом.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Взять только то, что уже лежит на диске: сеть не запускается, звук не читается.
    Stored,
    /// Чего нет на диске, услышать.
    Everything,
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

    /// Фразы файла, которые задевают отрезок, по порядку. Остальной файл не просматривается.
    pub fn between(&self, source: &Path, range: MediaRange) -> impl Iterator<Item = &Spoken> {
        let sections = self.0.get(source).into_iter();
        let near = sections.flat_map(move |all| all.range(Section::around(range)));
        near.flat_map(|(_, spoken)| spoken)
            .filter(move |spoken| spoken.start < range.end && spoken.end > range.start)
    }

    /// Не появилось ли нового с тех пор, как сделана копия `other`. Сами тексты не сравниваются.
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Искали ли запинки во всех известных фразах. В текстах прежних версий их нет.
    pub fn knows_hums(&self) -> bool {
        let sections = self.0.values().flat_map(BTreeMap::values);
        sections.flatten().all(|spoken| spoken.hums.is_some())
    }

    fn forget(&mut self, source: &Path) {
        if self.0.contains_key(source) {
            Arc::make_mut(&mut self.0).remove(source);
        }
    }

    fn put(&mut self, source: &Path, section: Section, spoken: Vec<Spoken>) {
        let files = Arc::make_mut(&mut self.0);
        let sections = files.entry(source.to_owned()).or_default();
        sections.insert(section, spoken);
    }
}

/// Готовые тексты без сети и диска: по ним проверяется всё, что стоит дальше.
#[cfg(any(test, feature = "test-support"))]
impl FromIterator<(PathBuf, Vec<Spoken>)> for Transcripts {
    fn from_iter<T: IntoIterator<Item = (PathBuf, Vec<Spoken>)>>(files: T) -> Self {
        let mut transcripts = Self::default();
        for (source, spoken) in files {
            let mut sections = BTreeMap::<_, Vec<_>>::new();
            for spoken in spoken {
                let section = Section::at(spoken.start);
                sections.entry(section).or_default().push(spoken);
            }
            for (section, spoken) in sections {
                transcripts.put(&source, section, spoken);
            }
        }
        transcripts
    }
}

#[cfg(test)]
mod tests;
