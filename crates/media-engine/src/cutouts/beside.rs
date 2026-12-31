//! Кадры файла по соседству с показанными.
//!
//! Одних показанных картинке мало. На замедлении кадр файла плавно сменяется следующим, и маска нужна обоим, а край успокаивают ещё по соседям с обеих сторон. Отмеряют это
//! кадрами файла, а не временем монтажа: на десятой доле скорости один кадр файла стоит на экране десять кадров монтажа, и запас, отмеренный в них, до соседа не достаёт. Сколько
//! кадров берут, говорят те, кто рисует: второй счёт однажды разошёлся бы с картинкой, и экспорт отказал бы из-за маски, которой никто не готовил.
use super::{Films, OpenFilm, making::HOLDER_FIT, walk::Walk};
use crate::{
    error::Result,
    render::{BLENDS_AHEAD, QUIET_NEIGHBOURS, study::StudyDirection},
    time::{MediaRange, MediaTime},
    timeline::{Cutout, CutoutNeed},
};
use gpu::Gpu;

const TICK: MediaTime = MediaTime::from_ticks(1);

/// Сколько кадров файла нужно за краями отрезка.
#[derive(Clone, Copy, Debug)]
pub(super) struct Beside {
    pub(super) before: usize,
    pub(super) after: usize,
}

/// Больше картинка не возьмёт: кадр, в который переходит последний показанный, и по соседу для спокойного края.
pub(super) const BESIDE: Beside = Beside {
    before: QUIET_NEIGHBOURS,
    after: BLENDS_AHEAD + QUIET_NEIGHBOURS,
};

/// Плёнка, которую показывают: с мягким краем, если он нужен. `None` — её ещё нет.
pub(super) fn last_film(cutout: &Cutout) -> Option<OpenFilm> {
    let films = Films::of(cutout).ok()?;
    OpenFilm::open(&films.fine.unwrap_or(films.rough))
}

/// Та же просьба вместе с соседними кадрами. В файл за ними заглядывают, только если на плёнке их ещё нет.
pub(super) fn with_neighbours(gpu: &Gpu, need: &CutoutNeed) -> Result<CutoutNeed> {
    let CutoutNeed { cutout, span } = need;
    let known = last_film(cutout).and_then(|film| film.reach(*span, BESIDE));
    let span = match known {
        Some(known) => known,
        None => {
            let last = span.end.saturating_sub(TICK);
            let after = edge(gpu, cutout, StudyDirection::Later, (last, BESIDE.after))?;
            let before = edge(
                gpu,
                cutout,
                StudyDirection::Earlier,
                (span.start, BESIDE.before),
            )?;
            MediaRange::new(span.start.min(before), span.end.max(after))
        }
    };
    Ok(CutoutNeed {
        cutout: cutout.clone(),
        span,
    })
}

/// Дальний край соседа номер `count` у кадра, который виден в момент `at`. Файл кончился раньше — миг за его крайним кадром: тот, кто считает маску, дойдёт до конца и растянет её
/// на всё, что дальше.
fn edge(
    gpu: &Gpu,
    cutout: &Cutout,
    direction: StudyDirection,
    (at, count): (MediaTime, usize),
) -> Result<MediaTime> {
    let mut walk = Walk::open(gpu, cutout, at, direction, HOLDER_FIT)?;
    let mut edge = at;
    for _ in 0..=count {
        let shown = walk.next()?;
        edge = match (direction, shown) {
            (StudyDirection::Later, Some(shown)) => {
                shown.until.unwrap_or(shown.from.saturating_add(TICK))
            }
            (StudyDirection::Later, None) => return Ok(edge.saturating_add(TICK)),
            (StudyDirection::Earlier, Some(shown)) => shown.from,
            (StudyDirection::Earlier, None) => {
                return Ok(edge.saturating_sub(TICK).max(MediaTime::ZERO));
            }
        };
    }
    Ok(edge)
}

#[cfg(test)]
#[path = "beside_tests.rs"]
mod tests;
