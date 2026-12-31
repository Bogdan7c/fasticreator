//! Накидка от первого кадра до последнего. Своего потока у неё нет: её просит служба ядра, а в готовый файл — экспорт.
use super::{
    CELLS,
    cover::cover,
    flat::{FlatView, Gains, SAMPLES},
    optics::{Filming, FrameEdges, filming},
    shelf::{Laid, Weaver, condemn, laid_on, path_by, tidy},
};
use crate::{
    error::{EngineError, Result},
    fingerprint::SeenFile,
    render::study::{StudyDirection, StudyFit, StudyReader},
    timeline::{Veil, VeilFrame, VeilNeed},
};
use gpu::Gpu;
use std::sync::atomic::{AtomicBool, Ordering};

/// Крупнее кадр не нужен: распрямлённый вид всё равно меньше.
const LONGEST_SIDE: u32 = 1920;
/// Меньше кадров о чистой поверхности ничего не говорят.
const LEAST_FRAMES: usize = 5;
/// Поверхность, которая отличается сама от себя сильнее, меняется: на ней что-то показывают.
const LIVELY: f32 = 0.06;

/// Готовит одну накидку, если её ещё нет, и кладёт на полку. `shelf_limit` — сколько байт им всем можно там занять: старые уходят. `watch` получает готовую долю,
/// от нуля до единицы, и отвечает, нужна ли накидка ещё; отвечать можно и не сразу: пока он молчит, счёт стоит.
pub fn cover_up(
    gpu: &Gpu,
    veil: &Veil,
    shelf_limit: u64,
    watch: &mut dyn FnMut(f32) -> bool,
) -> Result<()> {
    make(gpu, veil, watch)?;
    if let Err(error) = tidy(veil.shelf.folder(), shelf_limit) {
        // Работе это не мешает: место освободится в следующий раз.
        eprintln!("Старые накидки не удалены: {error}");
    }
    Ok(())
}

/// Накидка, которую не досчитали.
#[derive(Debug, PartialEq, Eq)]
pub struct NotMade {
    /// Которая из тех, о ком просили.
    pub need: usize,
    pub error: EngineError,
}

/// Готовит всё, чего не хватает, и только потом возвращается: в готовом файле рука должна пройти перед наклейкой. Поверхность, на которой закрытое узнать не по чему, экспорт не
/// останавливает: в окне клип выглядит так же. А накидка, которая просто не вышла, — ошибка: в файле не оказалось бы того, что человек видел.
pub fn make_now(
    gpu: &Gpu,
    needs: &[VeilNeed],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> std::result::Result<(), NotMade> {
    let count = needs.len() as f32;
    for (done, need) in needs.iter().enumerate() {
        let mut watch = |share: f32| {
            progress((done as f32 + share) / count);
            !cancel.load(Ordering::Relaxed)
        };
        let made = make(gpu, &need.veil, &mut watch);
        if matches!(laid_on(&need.veil), Ok(Some(_))) {
            continue;
        }
        made.map_err(|error| NotMade { need: done, error })?;
    }
    Ok(())
}

/// Считает одну накидку, если её ещё нет. `watch` получает готовую долю и отвечает, продолжать ли.
fn make(gpu: &Gpu, veil: &Veil, watch: &mut dyn FnMut(f32) -> bool) -> Result<()> {
    let file = SeenFile::of(&veil.source)?;
    // Испорченную считают заново: одного имени на полке мало.
    match laid_on(veil) {
        Ok(Some(Laid::Ready(_))) => return Ok(()),
        Ok(Some(Laid::Hopeless(why))) => return Err(why),
        Ok(None) | Err(_) => {}
    }
    let made = weave(gpu, (veil, &file), watch);
    if let Err(why) = &made
        && *why != EngineError::Cancelled
    {
        // Ролик заменили посреди дела: неудача говорит о том, чего на месте уже нет.
        file.check()?;
        if let Err(error) = condemn((veil, &file), why) {
            // Ответ от этого не меняется: ролик просто посмотрят ещё раз.
            eprintln!("Приговор накидке не записан: {error}");
        }
    }
    made
}

/// Смотрит весь ролик и кладёт накидку на полку. `file` — каким его застали.
fn weave(
    gpu: &Gpu,
    (veil, file): (&Veil, &SeenFile),
    watch: &mut dyn FnMut(f32) -> bool,
) -> Result<()> {
    let path = path_by(file, veil);
    let sure: Vec<VeilFrame> = veil
        .frames
        .iter()
        .filter(|it| it.is_sure)
        .copied()
        .collect();
    if sure.len() < LEAST_FRAMES {
        return Err(EngineError::NothingToTrack);
    }
    /// Первый проход — только редкие кадры, второй — все: доли работы примерно такие.
    const LEARNING: f32 = 0.25;
    let view = FlatView::new(gpu.clone())?;
    let samples = sure.len().min(SAMPLES);
    let mut reader = open(gpu, veil)?;
    let mut learned = 0;
    for number in 0..samples {
        // Кадры разбросаны по всей длине, но краёв не касаются.
        let frame = &sure[(2 * number + 1) * sure.len() / (2 * samples)];
        if !watch(LEARNING * number as f32 / samples as f32) {
            return Err(EngineError::Cancelled);
        }
        if let Some(picture) = reader.frame(frame.from)?
            && view.sample(learned, &picture.picture, &frame.surface)?
        {
            learned += 1;
        }
    }
    if learned < LEAST_FRAMES {
        return Err(EngineError::NothingToTrack);
    }
    if view.learn(learned)? > LIVELY {
        return Err(EngineError::SurfaceChanges);
    }
    // Читатель идёт только вперёд: для второго прохода файл открывается заново.
    drop(reader);
    let mut reader = open(gpu, veil)?;
    let mut weaver = Weaver::default();
    let mut edges = Vec::with_capacity(veil.frames.len());
    let mut gains = Vec::with_capacity(veil.frames.len());
    let mut width = 1.0;
    for (number, frame) in veil.frames.iter().enumerate() {
        let share = number as f32 / veil.frames.len() as f32;
        if !watch(LEARNING + (1.0 - LEARNING) * share) {
            return Err(EngineError::Cancelled);
        }
        let Some(picture) = reader.frame(frame.from)? else {
            break;
        };
        width = f64::from(picture.picture.width());
        // Поверхность, которую не распрямить, не закрыта ничем, а свет на ней прежний.
        match view.look(&picture.picture, &frame.surface)? {
            Some(seen) => {
                weaver.add(frame.from, &cover(&seen.strangeness));
                edges.push(seen.edges);
                gains.push(seen.gains);
            }
            None => {
                weaver.add(frame.from, &[]);
                edges.push(FrameEdges::default());
                gains.push(vec![[1.0; 3]; CELLS * CELLS]);
            }
        }
    }
    let filming = filming(&edges, &shifts(&veil.frames, width));
    let softness = filming.softness.iter().map(|it| it / width).collect();
    let filming = Filming {
        softness,
        ..filming
    };
    file.check()?;
    weaver.write(&path, &filming, &without_blinks(&gains))
}

/// Свет, из которого убраны промахи одиночных кадров: у каждой клетки середина по трём соседним.
/// Настоящая перемена света длится дольше и остаётся как была.
fn without_blinks(gains: &[Gains]) -> Vec<Gains> {
    let last = gains.len().saturating_sub(1);
    let calm = |place: usize, cell: usize, channel: usize| {
        let near = [place.saturating_sub(1), place, (place + 1).min(last)];
        let [a, b, c] = near.map(|place| gains[place][cell][channel]);
        a.min(b).max(a.max(b).min(c))
    };
    (0..gains.len())
        .map(|place| {
            let cells = 0..gains[place].len();
            cells
                .map(|cell| [0, 1, 2].map(|channel| calm(place, cell, channel)))
                .collect()
        })
        .collect()
}

/// На сколько пикселей поверхность сдвигается за каждый кадр. `width` — ширина картинки.
fn shifts(frames: &[VeilFrame], width: f64) -> Vec<[f64; 2]> {
    let middle = |frame: &VeilFrame| {
        let corners = frame.surface.0;
        [0, 1].map(|axis| corners.iter().map(|it| it[axis]).sum::<f64>() / 4.0 * width)
    };
    let last = frames.len().saturating_sub(1);
    (0..frames.len())
        .map(|place| {
            // Выдержка стоит посередине между соседними кадрами.
            let (before, after) = (place.saturating_sub(1), (place + 1).min(last));
            let (from, to) = (middle(&frames[before]), middle(&frames[after]));
            let steps = (after - before).max(1) as f64;
            [0, 1].map(|axis| (to[axis] - from[axis]) / steps)
        })
        .collect()
}

fn open(gpu: &Gpu, veil: &Veil) -> Result<StudyReader> {
    let first = veil.frames.first().ok_or(EngineError::NothingToTrack)?;
    let opened = StudyReader::open(
        gpu.clone(),
        veil.source.clone(),
        veil.profile,
        StudyDirection::Later,
        first.from,
        StudyFit::Longest(LONGEST_SIDE),
    )?;
    opened.ok_or(EngineError::NothingToTrack)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_wrong_frame_does_not_blink_but_a_lamp_does() {
        // Третий кадр ошибся, а с шестого лампа погасла.
        let lit = [1.0, 1.0, 1.6, 1.0, 1.0, 0.4, 0.4, 0.4];
        let gains: Vec<Gains> = lit.iter().map(|it| vec![[*it; 3]; 2]).collect();
        let calm = without_blinks(&gains);
        let calm: Vec<f32> = calm.iter().map(|it| it[1][2]).collect();
        assert_eq!(calm, [1.0, 1.0, 1.0, 1.0, 1.0, 0.4, 0.4, 0.4]);
    }
}
