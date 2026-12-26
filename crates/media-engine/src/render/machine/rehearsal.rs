//! Проба шагов: сколько видеокарта тратит на одно место памяти. Начинают с одной группы и берут больше, только если по
//! прежнему замеру это займёт короткое время.
use super::{
    MachineStore,
    forge::GROUP,
    store::{Batch, Need, RunKey, Walk},
};
use crate::{
    effect_cost::{EffectCost, ItemPrices},
    error::{EngineError, Result},
    render::passes::Passes,
    timeline::Past,
};
use effect_catalog::Settings;
use gpu::{GpuFault, TimingFeed};
use std::time::Duration;

/// Дольше одна проба длиться не должна.
const LONGEST: Duration = Duration::from_millis(200);
/// Во сколько раз растёт следующая проба.
const GROWTH: u32 = 16;
/// Каждый размер пробуют дважды: спящая видеокарта первый раз считает медленнее.
const REPEATS: usize = 2;

/// Цена расчёта, в наносекундах.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::render) struct StepCost {
    /// Заход каждого шага на одно место его памяти.
    pub(in crate::render) items: ItemPrices,
    /// Весь расчёт за шестидесятую долю секунды.
    pub(in crate::render) moment: f64,
}

impl MachineStore {
    /// Меряет шаги эффекта. `None` — памяти у него нет.
    ///
    /// Чужая работа удлинила бы шаги, поэтому на видеокарте её в это время быть не должно.
    pub(in crate::render) fn rehearse(
        &mut self,
        passes: &mut Passes,
        settings: &Settings,
        past: &Past,
        sides: [f64; 2],
    ) -> Result<Option<StepCost>> {
        let effect = settings.effect();
        let Some(machine) = effect.machine() else {
            return Ok(None);
        };
        let need = Need {
            past,
            cost: EffectCost::BUILT_IN,
            sides,
            frame: 1,
        };
        let work = self.forged.work(passes, effect, machine)?;
        let run = self.started(effect, work, RunKey::of(effect, need), need)?;
        let gpu = passes.gpu().clone();
        let feed = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
        let mut walk = Walk::new(gpu.clone(), &mut self.pool, machine, need, self.room);
        let memories = walk.empty(&run)?;
        let step = past.0.step(0);
        let mut found = StepCost::default();
        for (place, own) in machine.steps().iter().enumerate() {
            if !settings.steps(own) {
                continue;
            }
            let over = machine.place_of(own.over()).unwrap_or_default();
            let count = run.sizes.count(over);
            let mut tried = GROUP.min(count);
            let cost = loop {
                let mut fastest = Duration::MAX;
                for _ in 0..REPEATS {
                    walk.batch = Batch::default();
                    walk.only(&run, (&memories, place), &step, tried)?;
                    walk.send(&run, None)?;
                    fastest = fastest.min(walk.measured(&feed)?);
                }
                let cost = fastest.as_secs_f64() * 1e9 / f64::from(tried);
                let next = tried.saturating_mul(GROWTH).min(count);
                if next == tried || cost * f64::from(next) > LONGEST.as_secs_f64() * 1e9 {
                    break cost;
                }
                tried = next;
            };
            found.items.learn(place, cost);
            let turns = f64::from(settings.count(own.repeat()));
            let pace = f64::from(machine.steps_per_second()) / 60.0;
            found.moment += cost * f64::from(count) * turns * pace;
        }
        Ok(Some(found))
    }
}

impl Walk<'_> {
    /// Сколько видеокарта считала последнюю отправку.
    fn measured(&mut self, feed: &TimingFeed) -> Result<Duration> {
        let sent = self.last.take();
        let sent = sent.ok_or_else(|| EngineError::Gpu("проба шага не отправлена".into()))?;
        self.gpu.wait(sent, super::store::PATIENCE)?;
        if let Some(reason) = self.gpu.lost() {
            return Err(EngineError::gpu(GpuFault::Lost, reason));
        }
        let mut timings = feed.take().timings.into_iter();
        let timing = timings.find(|timing| timing.submission == sent);
        // Без замера шаг показался бы бесплатным.
        let timing =
            timing.ok_or_else(|| EngineError::Gpu("видеокарта не измерила время шага".into()))?;
        let milliseconds: f64 = timing.spans.iter().map(|span| span.milliseconds).sum();
        Ok(Duration::from_secs_f64(milliseconds.max(0.0) / 1e3))
    }
}
