//! Что готовят впрок: чего ещё нет, в каком порядке это нужно и что уже лежит готовым.
//!
//! Считать план нельзя ни в кадре окна, ни там, где решают за все службы разом: он ходит на диск за каждым файлом монтажа. Поэтому считает его свой поток, а спрашивают
//! готовый ответ.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`proxies`] | Каким файлам нужны лёгкие копии |
//! | [`known_proxies`] | Последний такой план: его спрашивают окно и службы |
//! | [`footage`] | Чего не хватает клипам, которые просили убрать шум, прибавить деталей и сделать кадры плавными |
//! | [`known_footage`] | Последний такой план |
//! | [`frames`] | Какие куски монтажа нарисовать впрок |
//! | [`known_frames`] | Последний такой план и то, что известно о цене кадров |
//! | [`known_physics`] | Какая физика монтажа на экране уже лежит файлом |
//! | [`planned`] | Поток планов: общее у всех |
pub mod edges;
pub mod footage;
pub mod frames;
pub mod known_footage;
pub mod known_frames;
pub mod known_physics;
pub mod known_proxies;
mod planned;
pub mod proxies;

pub use known_footage::KnownFootage;
pub use known_frames::{AskedFrames, CostsOfCard, KnownFrames, OnScreen};
pub use known_physics::KnownKept;
pub use known_proxies::{CardNotes, KnownProxies, Loss, NotesOfCard};

use crate::format_trials::FormatTrials;
use crate::{
    automation::SoundAutomation, effect_permits::EffectPermits, model::project::Project,
    plan::PlaybackPlan, shelves::Shelves, timeline::build_timeline,
};
use frames::FrameRules;
use media_engine::{
    films::{FilmFormat, FilmQuality, FilmStyle},
    timeline::Timeline,
};

/// Как человек просил готовить монтаж впрок.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AheadRules {
    /// Улучшать ли кадры файлов, пока о них никто не просил. Нет — это сделает экспорт.
    pub in_background: bool,
    /// Чем писать. `None` — форматом, который не подвёл.
    pub format: Option<FilmFormat>,
    pub quality: FilmQuality,
    /// Какие куски монтажа рисовать впрок.
    pub frames: FrameRules,
}

impl AheadRules {
    /// Чем писать следующий кусок. `trials` — с какими форматами видеокарта справилась.
    pub fn style(&self, trials: &FormatTrials) -> FilmStyle {
        FilmStyle {
            format: self.format.unwrap_or_else(|| trials.best()),
            quality: self.quality,
        }
    }
}

/// Монтаж, собранный ради одного вопроса, какие файлы в нём видны и о чём просят клипы: ни физики, ни звука он не знает. `None` — такой не покажет и окно.
pub fn timeline_of(project: &Project, shelves: &Shelves) -> Option<Timeline> {
    let plan = PlaybackPlan::snapshot(project).ok()?;
    Some(build_timeline(
        &plan,
        &Default::default(),
        &SoundAutomation::default(),
        shelves,
        &EffectPermits::default(),
    ))
}
