//! Маска от первого до последнего кадра. Своего потока у неё нет: её просит служба ядра, а в готовый файл — экспорт.
use super::{
    Films, MakingOrder, OpenFilm,
    making::{Watch, make},
    scouts::Networks,
};
use crate::{error::Result, timeline::CutoutNeed};
use gpu::Gpu;
use neural::{Neural, Urgency};
use std::sync::atomic::{AtomicBool, Ordering};

/// Как вырезать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manner {
    pub order: MakingOrder,
    /// Ждут ли маску прямо сейчас.
    pub urgency: Urgency,
}

/// Досчитывает одну маску, если на плёнках чего-то не хватает. Готовые кадры остаются на диске, чем бы ни кончилось, и в следующий раз начинают с них. Пока идёт счёт, плёнки
/// под замком: писать в них может кто-то один.
///
/// `is_wanted` спрашивают перед каждым кадром и всё время, пока ждут сеть или плёнку; ответ «нет» — [`EngineError::Cancelled`]. Отвечать можно и не сразу: пока он
/// молчит, счёт стоит. `report` слышит готовую долю, от нуля до единицы.
///
/// [`EngineError::Cancelled`]: crate::error::EngineError::Cancelled
pub fn cut_out(
    (gpu, neural): (&Gpu, &Neural),
    need: &CutoutNeed,
    manner: Manner,
    is_wanted: &dyn Fn() -> bool,
    report: &dyn Fn(f32),
) -> Result<()> {
    let crew = Networks {
        gpu,
        neural,
        cutout: &need.cutout,
        urgency: manner.urgency,
    };
    make(gpu, &crew, need, manner.order, &Watch { is_wanted, report })
}

/// Досчитывает всё, чего не хватает, и только потом возвращается: в готовом файле маска обязана быть целой.
/// Маска, которая не вышла, — ошибка экспорта: без неё в кадр попал бы фон, который человек убрал.
pub fn make_now(
    gpu: &Gpu,
    neural: &Neural,
    needs: &[CutoutNeed],
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<()> {
    let count = needs.len() as f32;
    let manner = Manner {
        order: MakingOrder::Whole,
        urgency: Urgency::Interactive,
    };
    for (done, need) in needs.iter().enumerate() {
        let is_wanted = || !cancel.load(Ordering::Relaxed);
        let report = |share: f32| progress((done as f32 + share) / count);
        cut_out((gpu, neural), need, manner, &is_wanted, &report)?;
    }
    Ok(())
}

/// Чего из этого ещё нет на диске.
pub fn missing(needs: Vec<CutoutNeed>) -> Vec<CutoutNeed> {
    needs.into_iter().filter(|need| !is_ready(need)).collect()
}

/// Есть ли на диске вся маска.
pub fn is_ready(need: &CutoutNeed) -> bool {
    let films = Films::of(&need.cutout).ok();
    let last = films.map(|films| films.fine.unwrap_or(films.rough));
    let film = last.as_deref().and_then(OpenFilm::open);
    film.is_some_and(|film| film.covers(need.span))
}
