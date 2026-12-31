//! Приборы числами: то же, что они рисуют, для программ, которым картинка ни к чему.
//!
//! Счётчики и шейдеры те же, поэтому числа не могут разойтись с прибором на экране. Точки кадра складывает видеокарта, процессору достаётся
//! несколько килобайт готового.
use super::{
    Counted, Extremes, GROUP, Pending, ScopePainter, Subject, count, counters, find_edges,
    pending::number,
    shaders::{Shaders, bins},
};
use crate::error::Result;
use gpu::{Dispatch, Slice};

const LEVELS: usize = bins::LEVELS as usize;
const PLANES: usize = bins::PLANES as usize;
const COLUMNS: usize = bins::COLUMNS as usize;
const SECTORS: usize = bins::SECTORS as usize;
const SECTOR_NUMBERS: usize = bins::SECTOR_NUMBERS as usize;

/// Столбец волны у одного цвета, доли от чёрного до белого. Сотая часть точек с каждого края — шум, и в счёт она не идёт.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveColumn {
    pub low: f32,
    pub high: f32,
}

/// Одно направление векторскопа.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Direction {
    pub points: u32,
    /// Средняя и самая большая насыщенность: доли, в которых она лежит на приборе.
    pub mean: f32,
    pub most: f32,
}

/// Всё, что показывают приборы.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeNumbers {
    /// Сколько точек посчитано: большой кадр считают не каждой точкой.
    pub points: u32,
    pub extremes: Extremes,
    /// Красный, зелёный, синий и яркость: сколько точек у каждой из 256 ступеней.
    pub histogram: [Vec<u32>; PLANES],
    /// Те же четыре плоскости, слева направо. `None` — в столбец не попало ни одной точки.
    pub wave: [Vec<Option<WaveColumn>>; PLANES],
    /// Направления по кругу, начиная вправо и дальше вверх по прибору, поровну на каждое.
    pub directions: Vec<Direction>,
    /// Точки без цвета: серые, белые и чёрные.
    pub neutral: u32,
}

impl ScopePainter {
    /// Считает кадр. Видеокарту не ждёт.
    pub fn measure<'a>(
        &mut self,
        subject: impl Into<Subject<'a>>,
    ) -> Result<Pending<ScopeNumbers>> {
        let subject = subject.into();
        let columns = Counted::of(subject.picture).columns as usize;
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Числа приборов");
        let bins = counters(&mut self.bins, &self.gpu)?;
        let shaders = Shaders::ready(&mut self.shaders, &self.gpu)?;
        count(
            &mut recorder,
            shaders,
            subject.picture,
            subject.within,
            &bins,
        )?;
        find_edges(&mut recorder, shaders, &bins)?;
        recorder.dispatch(&Dispatch {
            pipeline: &shaders.sectors,
            textures: &[],
            buffers: &[&bins],
            parameters: &[],
            groups: [LEVELS as u32 / GROUP, LEVELS as u32 / GROUP, 1],
        })?;
        let from = Slice {
            buffer: &bins,
            offset: bins::NUMBERS_AT,
        };
        let numbers = recorder.download(from, bins::NUMBERS_BYTES)?;
        recorder.end_span(span);
        let submission = recorder.submit()?;
        Ok(Pending::new(
            self.gpu.clone(),
            numbers,
            submission,
            move |bytes| read(bytes, columns),
        ))
    }
}

fn read(bytes: &[u8], columns: usize) -> ScopeNumbers {
    let whole = |place| number(bytes, place, u32::from_le_bytes);
    let part = |place| number(bytes, place, f32::from_le_bytes);
    let planes: [usize; PLANES] = std::array::from_fn(|plane| plane);
    let totals = [0, 1, 2].map(|place| whole(bins::TOTALS_IN_NUMBERS + place));
    let column = |plane: usize, column: usize| {
        let first = bins::EDGES_IN_NUMBERS + (plane * COLUMNS + column) * 2;
        let (low, high) = (part(first), part(first + 1));
        // Отрицательный край ставит шейдер там, где считать было нечего.
        (low >= 0.0).then_some(WaveColumn { low, high })
    };
    let directions = (0..SECTORS).map(|sector| {
        let first = bins::SECTORS_IN_NUMBERS + sector * SECTOR_NUMBERS;
        let points = whole(first);
        let saturation = |sum: u32, of: u32| sum as f32 / of.max(1) as f32 / bins::SATURATION_SCALE;
        Direction {
            points,
            mean: saturation(whole(first + 1), points),
            most: saturation(whole(first + 2), 1),
        }
    });
    ScopeNumbers {
        points: totals[2],
        extremes: Extremes::of(totals),
        histogram: planes.map(|plane| {
            (0..LEVELS)
                .map(|level| whole(plane * LEVELS + level))
                .collect()
        }),
        wave: planes.map(|plane| (0..columns).map(|own| column(plane, own)).collect()),
        directions: directions.collect(),
        neutral: whole(bins::SECTORS_IN_NUMBERS + SECTORS * SECTOR_NUMBERS),
    }
}
