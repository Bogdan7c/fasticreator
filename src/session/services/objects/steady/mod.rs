//! Стабилизация: как шла камера и куда из-за этого сдвинуть каждый кадр.
//!
//! | Модуль | Что в нём |
//! | --- | --- |
//! | [`study`] | `stabilize.study`: измеряет движение камеры и придумывает по нему плавный путь |
//! | [`known`] | Память о том, что измерено, как идёт каждая просьба и каких краёв не хватает |
//! | [`progress`] | Чтение `stabilize.progress` |
//!
//! Кадры видеокарта читает и сравнивает сама. Сюда приходят только числа: путь камеры, по нескольку на кадр.
mod known;
mod progress;
pub mod study;

pub use known::{KnownSteady, SteadyState};

use super::{Served, masks::Hire};
use crate::{
    engine::{cache_gate::CacheGates, cache_kind::CacheKind, shelves::steady_shelf},
    session::works::underway::{Steps, Underway},
};
use media_engine::{
    Gpu,
    analysis::probe_until,
    error::EngineError,
    steady::{
        Filmed, Measured, Records, SteadyBy, SteadyNeed, SteadyShelf, SteadyWatch, Studied,
        solve_measured, watch_camera,
    },
};
use protocol::Refusal;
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
    shelf: SteadyShelf,
    gates: CacheGates,
    steps: Steps,
    records: Records,
}

impl OnCard {
    fn of(underway: &Underway<'_>, records: &Records) -> Result<Self, Refusal> {
        let tools = underway.tools();
        Ok(Self {
            gpu: underway.kit()?.gpu,
            shelf: steady_shelf(underway.settings().objects.shelf_limit),
            gates: tools.objects.memory().steady().gates().clone(),
            steps: underway.steps(),
            records: records.clone(),
        })
    }

    /// Берёт полку замеров на мгновение. Очистили её — и под рукой прежнего больше нет.
    fn on_shelf<T>(&self, act: impl FnOnce(&Records) -> T) -> Result<T, EngineError> {
        let is_over = || self.steps.should_stop();
        let shelf = self.gates.write(CacheKind::CameraMotion, &is_over);
        let shelf = shelf.ok_or(EngineError::Cancelled)?;
        self.records.stand_by(shelf.era());
        Ok(act(&self.records))
    }

    fn measured(
        &self,
        filmed: &Filmed,
        watch: &mut SteadyWatch<'_>,
    ) -> Result<Measured, EngineError> {
        let ready = self.on_shelf(|records| records.find(&self.shelf, filmed))??;
        if let Some(measured) = ready {
            return Ok(measured);
        }
        // Сам замер открывает файл раз и навсегда, и прервать это нельзя. Поэтому сперва файл читают там, где FFmpeg спрашивает, не пора ли бросить: на медленном диске ждать
        // придётся именно здесь.
        let steps = self.steps.clone();
        probe_until(&filmed.source, move || steps.should_stop())?;
        let measured = watch_camera(&self.gpu, filmed, watch)?;
        // Полку могли очистить и посреди замера. Сделан он по самому файлу, а не по тому, что на ней лежало, и потому верен и на пустой.
        self.on_shelf(|records| records.keep(&self.shelf, filmed, &measured))?;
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
        solve_measured(&self.shelf, need, measured.as_ref(), is_wanted)
    }
}
