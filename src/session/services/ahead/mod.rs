//! Службы, которые готовят и проверяют заранее: проба эффектов, работа впрок, физика.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`effects`] | `effect.check`: проба незнакомых эффектов, и чтение `effect.trials` |
//! | [`measure`] | `cache.measure`: какие форматы даются видеокарте, и чтение `cache.formats` |
//! | [`tries`] | `proxy.try`: проба записи, выбранной для лёгких копий |
//! | [`films`] | Что известно о записи плёнок кеша |
//! | [`helper`] | Помощник кеша: когда ему начинать, когда замереть и когда уйти |
//! | [`nurse`] | Помощник движка под присмотром ряда |
//!
//! Чем эти службы работают, лежит в [`Ahead`], одном поле общих инструментов, а что помнят — в [`KnownAhead`]. Окно спрашивает память отсюда же, без диска и без замка ядра.
pub mod effects;
pub mod films;
mod helper;
pub mod measure;
mod nurse;
pub mod tries;

use crate::{
    cache_making::{self, CacheTask, Minder, Stop},
    effect_trial::{HelperJudge, Judge, KnownEffects},
    session::works::{Served, attention::Attention, underway::Underway},
};
use media_engine::playback::Wake;
use protocol::Refusal;
use std::sync::Arc;

pub(super) fn all() -> Vec<Served> {
    vec![
        Served::by(effects::Check::default()),
        Served::by(measure::Measure),
        Served::by(tries::Try),
    ]
}

/// Кто пробует эффекты. Судью заводят на работу: итог зависит от видеокарты, а она бывает и своя, и окна.
pub type Judging = Arc<dyn Fn(&Underway<'_>) -> Result<Box<dyn Judge>, Refusal> + Send + Sync>;

/// Кто пишет плёнки кеша. Настоящий исполнитель — отдельный процесс, и живёт он не дольше одного дела.
pub type Making =
    Arc<dyn Fn(&CacheTask, &dyn Minder, &mut dyn FnMut(f32)) -> Result<(), Stop> + Send + Sync>;

/// Память служб этой папки: ни диска, ни видеокарты в ней нет. Копия — о том же самом.
#[derive(Clone, Default)]
pub struct KnownAhead {
    /// Что известно об эффектах, которых программа не знает сама.
    pub effects: KnownEffects,
    /// Что известно о записи плёнок кеша.
    pub films: films::KnownFilms,
}

/// Чьими руками работают эти службы.
#[derive(Clone)]
pub struct Makers {
    pub judging: Judging,
    pub making: Making,
}

impl Makers {
    /// Настоящие помощники.
    pub fn of_helpers() -> Self {
        Self {
            judging: judging_by_helpers(),
            making: Arc::new(cache_making::make),
        }
    }
}

/// Исполнители служб этой папки и то, что они помнят.
#[derive(Clone)]
pub struct Ahead {
    pub(super) judging: Judging,
    pub(super) making: Making,
    pub known: KnownAhead,
}

impl Ahead {
    /// `attention` будит того, кто решает, чего службам не хватает: по документу всего не узнать.
    pub fn new(makers: Makers, attention: &Attention) -> Self {
        let known = KnownAhead::default();
        let attention = attention.clone();
        let stir: Wake = Arc::new(move || attention.stir());
        known.effects.calls(Arc::clone(&stir));
        known.films.calls(stir);
        let Makers { judging, making } = makers;
        Self {
            judging,
            making,
            known,
        }
    }

    /// С настоящими помощниками.
    pub fn of_helpers(attention: &Attention) -> Self {
        Self::new(Makers::of_helpers(), attention)
    }
}

/// Проба в отдельном процессе, на той видеокарте, которая под рукой у служб.
fn judging_by_helpers() -> Judging {
    Arc::new(|underway| Ok(Box::new(HelperJudge::new(&underway.kit()?.gpu))))
}
