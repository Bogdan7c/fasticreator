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
    engine::shelves::steady_shelf,
    session::works::underway::{Steps, Underway},
};
use media_engine::{
    Gpu,
    analysis::probe_until,
    error::EngineError,
    steady::{Filmed, Records, SteadyNeed, SteadyShelf, SteadyWatch, Studied},
};
use protocol::Refusal;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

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
    let records = Arc::<Mutex<Records>>::default();
    Arc::new(move |underway| Ok(Box::new(OnCard::of(underway, &records)?)))
}

struct OnCard {
    gpu: Gpu,
    shelf: SteadyShelf,
    steps: Steps,
    records: Arc<Mutex<Records>>,
}

impl OnCard {
    fn of(underway: &Underway<'_>, records: &Arc<Mutex<Records>>) -> Result<Self, Refusal> {
        Ok(Self {
            gpu: underway.kit()?.gpu,
            shelf: steady_shelf(underway.settings().objects.shelf_limit),
            steps: underway.steps(),
            records: Arc::clone(records),
        })
    }

    /// Рука у службы одна, и ждать здесь некого.
    fn records(&self) -> MutexGuard<'_, Records> {
        // Замер попадает в память целиком: паника посреди нового прежних не портит.
        self.records.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Student for OnCard {
    fn measure(&mut self, filmed: &Filmed, watch: &mut SteadyWatch<'_>) -> Result<(), EngineError> {
        // Сам замер открывает файл раз и навсегда, и прервать это нельзя. Поэтому сперва файл читают там, где FFmpeg спрашивает, не пора ли бросить: на медленном диске ждать
        // придётся именно здесь.
        let steps = self.steps.clone();
        probe_until(&filmed.source, move || steps.should_stop())?;
        self.records()
            .measure(&self.gpu, &self.shelf, filmed, watch)
    }

    fn answer(
        &mut self,
        need: &SteadyNeed,
        watch: &mut SteadyWatch<'_>,
    ) -> Result<Studied, EngineError> {
        self.records().study(&self.gpu, &self.shelf, need, watch)
    }
}
