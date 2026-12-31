//! Службы, которые готовят и проверяют заранее: проба эффектов, работа впрок, физика.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`effects`] | `effect.check`: проба незнакомых эффектов, и чтение `effect.trials` |
//! | [`nurse`] | Помощник движка под присмотром ряда |
//!
//! Чем эти службы работают, лежит в [`Ahead`], одном поле общих инструментов, а что помнят — в [`KnownAhead`]. Окно спрашивает память отсюда же, без диска и без замка ядра.
pub mod effects;
mod nurse;

use crate::{
    effect_trial::{HelperJudge, Judge, KnownEffects},
    session::works::{Served, attention::Attention, underway::Underway},
};
use protocol::Refusal;
use std::sync::Arc;

pub(super) fn all() -> Vec<Served> {
    vec![Served::by(effects::Check::default())]
}

/// Кто пробует эффекты. Судью заводят на работу: итог зависит от видеокарты, а она бывает и своя, и окна.
pub type Judging = Arc<dyn Fn(&Underway<'_>) -> Result<Box<dyn Judge>, Refusal> + Send + Sync>;

/// Память служб этой папки: ни диска, ни видеокарты в ней нет. Копия — о том же самом.
#[derive(Clone, Default)]
pub struct KnownAhead {
    /// Что известно об эффектах, которых программа не знает сама.
    pub effects: KnownEffects,
}

/// Исполнители служб этой папки и то, что они помнят.
#[derive(Clone)]
pub struct Ahead {
    pub(super) judging: Judging,
    pub known: KnownAhead,
}

impl Ahead {
    /// `attention` будит того, кто решает, чего службам не хватает: по документу всего не узнать.
    pub fn new(judging: Judging, attention: &Attention) -> Self {
        let known = KnownAhead::default();
        let attention = attention.clone();
        known.effects.calls(Arc::new(move || attention.stir()));
        Self { judging, known }
    }

    /// С настоящими помощниками.
    pub fn of_helpers(attention: &Attention) -> Self {
        Self::new(judging_by_helpers(), attention)
    }
}

/// Проба в отдельном процессе, на той видеокарте, которая под рукой у служб.
pub fn judging_by_helpers() -> Judging {
    Arc::new(|underway| Ok(Box::new(HelperJudge::new(&underway.kit()?.gpu))))
}
