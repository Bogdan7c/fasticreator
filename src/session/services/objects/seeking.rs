//! Кто ищет предмет в файле и чем он связан с работой.
//!
//! Искатель о работах знает одно: рассказать о кадре и спросить, нужен ли он ещё. Поэтому настоящий и подставной ничем для службы не отличаются.
use super::known_paths::OwnPath;
use crate::{
    engine::{object_tracking::point_of, ports::input},
    model::{ids::MediaId, tracking::Outline},
    session::works::underway::Underway,
};
use media_engine::{
    analysis::probe_until,
    error::EngineError,
    tracking::{Sighting, TrackOrder, track},
};
use operations::wire::ids::Numbered as _;
use protocol::Refusal;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

/// Ведёт предмет по файлу и возвращается, когда кончил, не вышло или больше не нужно.
pub type Seek =
    Arc<dyn Fn(&TrackOrder, &Seeking<'_>) -> Result<(), Refusal> + Send + Sync + 'static>;

/// Поиск, который делает эта работа.
pub struct Seeking<'a> {
    pub(super) underway: &'a Underway<'a>,
    pub(super) path: &'a OwnPath,
    /// Чей путь: по рамке кладут углы там, где наклона не видно.
    pub(super) outline: Outline,
    /// О каком файле речь, если не выйдет.
    pub(super) source: MediaId,
    /// Готовая доля в битах `f32`.
    pub(super) share: AtomicU32,
}

impl Seeking<'_> {
    /// Нашёлся ещё один кадр. `share` — какая часть файла уже позади.
    pub fn sees(&self, sighting: &Sighting, share: f32) {
        self.path.add(point_of(sighting, &self.outline));
        self.share.store(share.to_bits(), Ordering::Relaxed);
    }

    /// Нужен ли предмет ещё. Спрашивают после каждого кадра и всё время, пока ждут чужого: каждый вопрос — признак жизни, взгляд на входы и рассказ о том, что
    /// накопилось.
    pub fn is_wanted(&self) -> bool {
        self.path.tell();
        let share = f32::from_bits(self.share.load(Ordering::Relaxed));
        self.underway.report_in_loop(share);
        !self.underway.should_stop()
    }

    /// Отказ движка словами для заказчика. Подробности с путями остаются владельцу.
    pub fn failed(&self, error: &EngineError) -> Refusal {
        if *error != EngineError::Cancelled {
            eprintln!("Предмет не отслежен: {error}");
        }
        input::engine_failed(error).with("media", self.source.name())
    }
}

/// Настоящий поиск: на видеокарте и общей очереди нейросетей.
pub(super) fn on_card() -> Seek {
    Arc::new(|order, seeking| {
        let kit = seeking.underway.kit()?;
        let failed = |error| seeking.failed(&error);
        // Сам поиск открывает файл раз и навсегда, и прервать это нельзя. Поэтому сперва файл читают там, где FFmpeg спрашивает, не пора ли бросить: на медленном
        // диске ждать придётся именно здесь.
        let steps = seeking.underway.steps();
        probe_until(&order.file, move || steps.should_stop()).map_err(failed)?;
        let is_wanted = || seeking.is_wanted();
        let mut sees = |sighting: Sighting, share| seeking.sees(&sighting, share);
        track(&kit.gpu, &kit.neural, order, &is_wanted, &mut sees).map_err(failed)
    })
}
