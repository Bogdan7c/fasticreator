//! Файлы, звук и речь.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`cache`] | `cache.clear`, `cache.tidy`: уборка кеша |
//! | [`captions`] | `captions.export`: субтитры файлом SRT |
//! | [`hear`] | `sound.hear`: волны, громкость и частоты файлов и инструментов |
//! | [`import`] | `media.import`: файлы человека становятся материалом проекта |
//! | [`renew`], [`known_files`] | `media.source.renew`: файл переписали под прежним именем, и проект узнаёт, что в нём теперь |
//! | [`check`] | `media.source.check`: те ли ещё файлы, из которых собран проект |
//! | [`clean_voices`], [`voice`] | `voice.clean`: голоса клипов чистятся от шума |
//! | [`speech`] | `speech.transcribe`, `speech.stop`: речь монтажа текстом |
//! | [`unfinished`] | `voice.find_unfinished`, `voice.restore`, `voice.discard`, `voice.set_aside`: записи голоса, которые никто не дописал |
//! | [`pages`] | `drawing.*`, `table.*`: рисунки и таблицы из файлов и слежение за ними |
pub mod cache;
pub mod captions;
pub mod check;
pub mod clean_voices;
#[cfg(test)]
pub mod fake;
mod files_input;
pub mod hear;
pub mod import;
mod known_files;
pub mod pages;
pub mod renew;
pub mod speech;
mod under_import;
pub mod unfinished;
pub mod voice;
mod wishes;

use crate::{
    drawings::SpareFonts,
    engine::{
        cache_care::{CacheCare, CacheKind},
        speech::SpeechListening,
    },
    model::time::Time,
    session::works::{Afresh, Served},
    spoken::gaps::GapRules,
};
use cache::{CacheRules, CacheShelf};
use clean_voices::{CleanVoices, Cleaner};
use kernel::ProjectTurn;
use known_files::KnownFiles;
use pages::{
    drawings::Drawings, followed::Followed, importing::Importing, refreshing::Refreshing,
    tables::Tables,
};
use speech::Speech;
use std::{io, path::Path, sync::Arc, time::Duration};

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
    /// Корзина системы.
    pub bin: Bin,
}

/// Кто слушает речь. Окно и служба без окна только передают его сюда, а распоряжается им служба.
pub type Ear = Arc<dyn SpeechListening>;

/// Убирает файл в корзину. Своё у проверок: настоящая корзина у человека одна.
pub type Bin = Arc<dyn Fn(&Path) -> io::Result<()> + Send + Sync>;

/// Из чего это собирают. Программа даёт настоящее, а проверка подставляет своё.
pub struct Means {
    pub fonts: SpareFonts,
    pub cache: CacheCare,
    pub cleaner: Cleaner,
    pub ear: Ear,
    pub bin: Bin,
}

/// Что эти службы помнят. Диска и видеокарты здесь нет. Копия — та же самая память.
#[derive(Clone)]
pub struct MediaMemory {
    /// Файлы проекта, за которыми следят: рисунки, таблицы, источники.
    pub pages: Followed,
    /// Какими прочитали файлы источников.
    pub files: KnownFiles,
    /// Сколько занято в кеше и не пора ли его прибрать.
    pub cache: CacheShelf,
    /// Какие голоса уже чистые.
    pub voices: CleanVoices,
    /// Что расслышано в речи и чего ещё хотят.
    pub speech: Speech,
}

impl MediaMemory {
    /// То, что эти службы помнят о проекте, переходит на этот.
    pub(in crate::session) fn opens(&self, project: ProjectTurn) {
        self.pages.opens(project);
        self.voices.opens(project);
        self.speech.opens(project);
    }
}

impl Media {
    /// `afresh` — тот же, что у всех служб: через него будят их, когда на диске что-то сменилось.
    pub fn new(means: Means, afresh: &Afresh) -> Self {
        let Means {
            fonts,
            cache,
            cleaner,
            ear,
            bin,
        } = means;
        let texts = cache.folder(CacheKind::Transcripts);
        let shelf = CacheShelf::new(&cache, afresh.clone());
        Self {
            memory: MediaMemory {
                pages: Followed::new(afresh.clone()),
                files: KnownFiles::default(),
                voices: CleanVoices::new(shelf.clone()),
                speech: Speech::new(ear, texts, afresh.clone()),
                cache: shelf,
            },
            fonts,
            cache,
            cleaner,
            bin,
        }
    }
}

/// Настройки этих служб, какими они были в миг просьбы.
#[derive(Clone, Debug, PartialEq)]
pub struct ChosenForMedia {
    /// Каким ложится рисунок, который только что ввезли.
    pub new_drawing: NewDrawing,
    /// Идёт ли новая таблица за своим файлом.
    pub tables_follow_files: bool,
    /// Как часто смотреть, не сменились ли файлы проекта.
    pub files_checked_every: Duration,
    /// Сколько кеша держать.
    pub cache: CacheRules,
    /// Какой моделью слушать речь. `None` — самой точной.
    pub speech_model: Option<Arc<str>>,
    /// Какие паузы в речи предлагать.
    pub gaps: GapRules,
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
        Served::by(renew::Renew),
        Served::by(check::Check),
        Served::by(Importing::<Drawings>::new()),
        Served::by(Refreshing::<Drawings>::new()),
        Served::by(Importing::<Tables>::new()),
        Served::by(Refreshing::<Tables>::new()),
        Served::by(voice::CleanVoice),
        Served::by(unfinished::FindUnfinished),
        Served::by(unfinished::Restore),
        Served::by(unfinished::Discard),
        Served::by(unfinished::SetAside),
        Served::by(speech::Transcribe),
        Served::by(speech::StopListening),
    ]
}
