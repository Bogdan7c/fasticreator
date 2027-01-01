//! Стабилизация: как шла камера и куда из-за этого сдвинуть каждый кадр.
//!
//! | Модуль | Что в нём |
//! | --- | --- |
//! | [`study`] | `stabilize.study`: измеряет движение камеры и придумывает по нему плавный путь |
//! | [`known`] | Память о том, что измерено, как идёт каждая просьба и каких краёв не хватает |
//! | [`progress`] | Чтение `stabilize.progress` |
//! | [`shelf`] | Полка замеров: что на диске, что под рукой и что с ними делает очистка кеша |
//!
//! Кадры видеокарта читает и сравнивает сама. Сюда приходят только числа: путь камеры, по нескольку на кадр.
mod known;
mod progress;
mod shelf;
pub mod study;

pub use known::{KnownSteady, SteadyState};

use super::{Served, masks::Hire};
use crate::{
    engine::shelves::steady_shelf,
    session::works::underway::{Steps, Underway},
};
use media_engine::{
    Gpu,
    analysis::probe_until,
    error::EngineError,
    steady::{
        Filmed, Measured, Records, SeenFilmed, SteadyBy, SteadyNeed, SteadyWatch, Studied,
        solve_measured, watch_camera,
    },
};
use protocol::Refusal;
use shelf::MotionShelf;
use std::sync::Arc;

pub(super) fn all() -> Vec<Served> {
    vec![Served::by(study::Study)]
}

/// Изучает движение камеры. Каждое дело слышит готовую долю и отвечает, нужно ли оно ещё.
pub trait Student {
    /// Измеряет движение по кадрам. Это и есть долгое: замер остаётся на диске и под рукой.
    fn measure(&mut self, filmed: &Filmed, watch: &mut SteadyWatch<'_>) -> Result<(), EngineError>;

    /// Придумывает плавный путь. Замера нет — сначала делает его.
    fn answer(
        &mut self,
        need: &SteadyNeed,
        watch: &mut SteadyWatch<'_>,
    ) -> Result<Studied, EngineError>;
}

/// Кто изучает камеру: видеокарту берут один раз на работу.
pub type SteadyMeans = Hire<Box<dyn Student>>;

/// Настоящий: на видеокарте. Последние замеры держит под рукой: ползунок силы двигают много раз подряд.
pub(super) fn on_card() -> SteadyMeans {
    let records = Records::default();
    Arc::new(move |underway| Ok(Box::new(OnCard::of(underway, &records)?)))
}

struct OnCard {
    gpu: Gpu,
    shelf: MotionShelf,
    steps: Steps,
}

impl OnCard {
    fn of(underway: &Underway<'_>, records: &Records) -> Result<Self, Refusal> {
        let tools = underway.tools();
        Ok(Self {
            gpu: underway.kit()?.gpu,
            shelf: MotionShelf {
                place: steady_shelf(underway.settings().objects.shelf_limit),
                gates: tools.objects.memory().steady().gates().clone(),
                records: records.clone(),
            },
            steps: underway.steps(),
        })
    }

    fn measured(
        &self,
        filmed: &Filmed,
        watch: &mut SteadyWatch<'_>,
    ) -> Result<Measured, EngineError> {
        let is_over = || self.steps.should_stop();
        let seen = SeenFilmed::of(filmed)?;
        let mut sought = self.shelf.find(&seen, &is_over)?;
        if let Some(measured) = sought.measured.take() {
            return Ok(measured);
        }
        // Сам замер открывает файл раз и навсегда, и прервать это нельзя. Поэтому сперва файл читают там, где FFmpeg спрашивает, не пора ли бросить: на медленном диске ждать
        // придётся именно здесь.
        let steps = self.steps.clone();
        probe_until(&filmed.source, move || steps.should_stop())?;
        let measured = watch_camera(&self.gpu, &seen, watch)?;
        self.shelf.keep(&sought, (&seen, &measured), &is_over)?;
        Ok(measured)
    }
}

impl Student for OnCard {
    fn measure(&mut self, filmed: &Filmed, watch: &mut SteadyWatch<'_>) -> Result<(), EngineError> {
        self.measured(filmed, watch).map(drop)
    }

    fn answer(
        &mut self,
        need: &SteadyNeed,
        watch: &mut SteadyWatch<'_>,
    ) -> Result<Studied, EngineError> {
        // Придумывают путь мигом, и доля тут стоит там, где её оставил замер.
        let mut share = 0.0;
        let measured = match &need.by {
            SteadyBy::Camera(filmed) => {
                let mut measuring = |passed| {
                    share = passed;
                    watch(passed)
                };
                Some(self.measured(filmed, &mut measuring)?)
            }
            SteadyBy::Object { .. } => None,
        };
        let is_wanted = &mut || watch(share);
        solve_measured(&self.shelf.place, need, measured.as_ref(), is_wanted)
    }
}
