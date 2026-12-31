//! Маска от первого до последнего кадра. Своего потока у неё нет: её просит служба ядра, а в готовый файл — экспорт.
use super::{
    Check, MakingOrder,
    beside::{BESIDE, last_film, with_neighbours},
    making::{Watch, make},
    scouts::Networks,
};
use crate::{
    error::{EngineError, Result},
    timeline::CutoutNeed,
};
use gpu::Gpu;
use neural::{Neural, Urgency};
use std::sync::atomic::{AtomicBool, Ordering};

/// Как вырезать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manner {
    pub order: MakingOrder,
    /// Ждут ли маску прямо сейчас.
    pub urgency: Urgency,
    pub check: Check,
}

/// Досчитывает одну маску, если на плёнках чего-то не хватает. Готовые кадры остаются на диске, чем бы ни кончилось, и в следующий раз начинают с них. Пока идёт счёт, плёнки
/// под замком: писать в них может кто-то один. Вместе с просимым считают и соседние кадры, без которых крайний не нарисовать.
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
    let need = &with_neighbours(gpu, need)?;
    let crew = Networks {
        gpu,
        neural,
        cutout: &need.cutout,
        urgency: manner.urgency,
    };
    let watch = Watch { is_wanted, report };
    match make(gpu, &crew, need, (manner.order, manner.check), &watch) {
        // На кадр, который понадобился по дороге, полагаться нельзя, а с ним и на остальные: их сверяют и считают заново.
        Err(EngineError::FilmDamaged(_)) if manner.check == Check::Index => {
            make(gpu, &crew, need, (manner.order, Check::EveryFrame), &watch)
        }
        outcome => outcome,
    }
}

/// Маска, которую не досчитали.
#[derive(Debug)]
pub struct NotMade {
    /// Которая из тех, о ком просили.
    pub need: usize,
    pub error: EngineError,
}

/// Досчитывает всё, чего не хватает, и только потом возвращается: в готовом файле маска обязана быть целой.
/// Маска, которая не вышла, — ошибка экспорта: без неё в кадр попал бы фон, который человек убрал.
pub fn make_now(
    gpu: &Gpu,
    neural: &Neural,
    needs: &[CutoutNeed],
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> std::result::Result<(), NotMade> {
    let count = needs.len() as f32;
    let manner = Manner {
        order: MakingOrder::Whole,
        urgency: Urgency::Interactive,
        check: Check::EveryFrame,
    };
    for (done, need) in needs.iter().enumerate() {
        let is_wanted = || !cancel.load(Ordering::Relaxed);
        let report = |share: f32| progress((done as f32 + share) / count);
        let made = cut_out((gpu, neural), need, manner, &is_wanted, &report);
        made.map_err(|error| NotMade { need: done, error })?;
    }
    Ok(())
}

/// Чего из этого ещё нет на диске или что там испорчено. Спрашивает экспорт, поэтому читают и сверяют каждый кадр: фон, который человек убрал, в готовый файл попасть не
/// должен. `None` — передумали.
pub fn missing(needs: Vec<CutoutNeed>, is_wanted: &dyn Fn() -> bool) -> Option<Vec<CutoutNeed>> {
    let mut lacking = Vec::new();
    for need in needs {
        if !is_ready(&need, is_wanted)? {
            lacking.push(need);
        }
    }
    Some(lacking)
}

/// Лежит ли на диске вся маска вместе с соседними кадрами, и цела ли она.
fn is_ready(need: &CutoutNeed, is_wanted: &dyn Fn() -> bool) -> Option<bool> {
    let Some(mut film) = last_film(&need.cutout) else {
        return Some(false);
    };
    // Чего нет, того и сверять незачем.
    let Some(span) = film.reach(need.span, BESIDE) else {
        return Some(false);
    };
    let damaged = film.forget_damaged(span, is_wanted).ok()?;
    Some(damaged.is_empty())
}
