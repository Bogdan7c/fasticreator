//! Файлы, звук и речь.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`cache`] | `cache.clear`, `cache.tidy`: уборка кеша |
//! | [`captions`] | `captions.export`: субтитры файлом SRT |
//! | [`hear`] | `sound.hear`: волны, громкость и частоты файлов и инструментов |
//! | [`import`] | `media.import`: файлы человека становятся материалом проекта |
//! | [`clean_voices`], [`voice`] | `voice.clean`: голоса клипов чистятся от шума |
//! | [`pages`] | `drawing.*`, `table.*`: рисунки и таблицы из файлов и слежение за ними |
pub mod cache;
pub mod captions;
pub mod clean_voices;
#[cfg(test)]
pub mod fake;
mod files_input;
pub mod hear;
pub mod import;
pub mod pages;
mod under_import;
pub mod voice;

use crate::{
    drawings::SpareFonts,
    engine::cache_care::CacheCare,
    model::time::Time,
    session::works::{Afresh, Served},
};
use cache::{CacheRules, CacheShelf};
use clean_voices::{CleanVoices, Cleaner};
use pages::{
    drawings::Drawings, followed::Followed, importing::Importing, refreshing::Refreshing,
    tables::Tables,
};
use std::time::Duration;

/// Чем работают эти службы. В наборе инструментов это одно поле: у каждой части служб своё, и друг о друге им знать незачем.
#[derive(Clone)]
pub struct Media {
    /// Что они помнят. По этой же памяти отвечают на чтения и решают, чего не хватает.
    pub memory: MediaMemory,
    /// Чем набирать надписи рисунков.
    pub fonts: SpareFonts,
    /// Кеш на диске.
    pub cache: CacheCare,
    /// Кто чистит голоса.
    pub cleaner: Cleaner,
}

/// Из чего это собирают. Программа даёт настоящее, а проверка подставляет своё.
pub struct Means {
    pub fonts: SpareFonts,
    pub cache: CacheCare,
    pub cleaner: Cleaner,
}

/// Что эти службы помнят. Диска и видеокарты здесь нет. Копия — та же самая память.
#[derive(Clone)]
pub struct MediaMemory {
    /// Файлы, за которыми идут рисунки и таблицы проекта.
    pub pages: Followed,
    /// Сколько занято в кеше и не пора ли его прибрать.
    pub cache: CacheShelf,
    /// Какие голоса уже чистые.
    pub voices: CleanVoices,
}

impl Media {
    /// `afresh` — тот же, что у всех служб: через него будят их, когда на диске что-то сменилось.
    pub fn new(means: Means, afresh: &Afresh) -> Self {
        let Means {
            fonts,
            cache,
            cleaner,
        } = means;
        let shelf = CacheShelf::new(&cache, afresh.clone());
        Self {
            memory: MediaMemory {
                pages: Followed::new(afresh.clone()),
                voices: CleanVoices::new(shelf.clone()),
                cache: shelf,
            },
            fonts,
            cache,
            cleaner,
        }
    }
}

/// Настройки этих служб, какими они были в миг просьбы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChosenForMedia {
    /// Каким ложится рисунок, который только что ввезли.
    pub new_drawing: NewDrawing,
    /// Идёт ли новая таблица за своим файлом.
    pub tables_follow_files: bool,
    /// Как часто смотреть, не сменились ли файлы рисунков и таблиц.
    pub files_checked_every: Duration,
    /// Сколько кеша держать.
    pub cache: CacheRules,
}

/// Каким ложится новый рисунок.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NewDrawing {
    /// Какую долю кадра он занимает.
    pub share: f32,
    /// Сколько длится его клип.
    pub length: Time,
    pub follows_file: bool,
}

pub(super) fn all() -> Vec<Served> {
    vec![
        Served::by(captions::ExportCaptions),
        Served::by(cache::Clear),
        Served::by(cache::Tidy::default()),
        Served::by(hear::Hear::default()),
        Served::by(import::Import::default()),
        Served::by(Importing::<Drawings>::new()),
        Served::by(Refreshing::<Drawings>::new()),
        Served::by(Importing::<Tables>::new()),
        Served::by(Refreshing::<Tables>::new()),
        Served::by(voice::CleanVoice),
    ]
}
