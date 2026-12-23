//! Зрение трекера на видеокарте: запоминает вид предмета и ищет его точки в новом кадре.
//! Кадры остаются в видеопамяти, процессору приходят только координаты точек.
use super::motion::Motion;
use crate::error::Result;
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Slice, Texture};
use projection::{Projection, Quad};
use std::time::Duration;

/// Клеток по каждой стороне предмета: по одной приметной точке из клетки.
pub(crate) const GRID: usize = 20;
const POINTS: usize = GRID * GRID;
/// Ближе к краю кадра окно вокруг точки уже не помещается.
const EDGE: u32 = 5;
/// Размеров картинки, от полного до уменьшенного в 32 раза.
const LEVELS: u32 = 6;
/// Предмет на самой мелкой картинке не должен стать меньше этого: окно накрыло бы один фон.
const SMALLEST_OBJECT: f64 = 14.0;
/// Дольше исправная видеокарта один кадр не считает.
const PATIENCE: Duration = Duration::from_secs(20);

struct Shaders {
    luma: ComputePipeline,
    shrink: ComputePipeline,
    pick: ComputePipeline,
    follow: ComputePipeline,
}

impl Shaders {
    fn build(gpu: &Gpu) -> Result<Self> {
        let build = |label, text| {
            let shared = include_str!("shaders/pyramid.wgsl");
            let wgsl = format!("const GRID = {GRID}u;\nconst EDGE = {EDGE};\n{shared}\n{text}");
            gpu.create_compute_pipeline(&ComputeSpec {
                label,
                wgsl: &wgsl,
                entry: "main",
            })
        };
        Ok(Self {
            luma: build("tracking/luma", include_str!("shaders/luma.wgsl"))?,
            shrink: build("tracking/shrink", include_str!("shaders/shrink.wgsl"))?,
            pick: build("tracking/pick", include_str!("shaders/pick.wgsl"))?,
            follow: build("tracking/follow", include_str!("shaders/follow.wgsl"))?,
        })
    }
}

/// Область кадра в пикселях: середина и половины сторон стрелками.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Area {
    pub(crate) center: [f64; 2],
    pub(crate) across: [f64; 2],
    pub(crate) down: [f64; 2],
}

impl Area {
    /// Та же область после движения предмета.
    pub(crate) fn moved(&self, motion: &Motion) -> Self {
        Self {
            center: motion.apply(self.center),
            across: motion.turn(self.across),
            down: motion.turn(self.down),
        }
    }

    pub(crate) fn contains(&self, point: [f64; 2]) -> bool {
        let from = [0, 1].map(|axis| point[axis] - self.center[axis]);
        [self.across, self.down].iter().all(|half| {
            let along = from[0] * half[0] + from[1] * half[1];
            along.abs() <= half[0] * half[0] + half[1] * half[1]
        })
    }

    /// Прямая рамка вокруг области в долях сторон кадра: левый, верхний, правый и нижний край.
    pub(crate) fn bounds(&self, size: [f64; 2]) -> [f32; 4] {
        let reach = [0, 1].map(|axis| self.across[axis].abs() + self.down[axis].abs());
        let edge = |axis: usize, side: f64| {
            let place = (self.center[axis] + side * reach[axis]) / size[axis];
            place.clamp(0.0, 1.0) as f32
        };
        [edge(0, -1.0), edge(1, -1.0), edge(0, 1.0), edge(1, 1.0)]
    }

    /// Углы области по часовой стрелке от левого верхнего.
    pub(crate) fn corners(&self) -> Quad {
        Quad([[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]).map(|[across, down]| {
            [0, 1]
                .map(|axis| self.center[axis] + across * self.across[axis] + down * self.down[axis])
        })
    }

    /// Лежит ли область в кадре целиком.
    pub(crate) fn is_within(&self, size: [f64; 2]) -> bool {
        let corners = self.corners().0;
        let mut places = corners.iter();
        places.all(|corner| (0..2).all(|axis| (0.0..=size[axis]).contains(&corner[axis])))
    }

    fn sides(&self) -> [f64; 2] {
        [self.across, self.down].map(|[x, y]| 2.0 * x.hypot(y))
    }

    pub(crate) fn shortest_side(&self) -> f64 {
        let [width, height] = self.sides();
        width.min(height)
    }

    pub(crate) fn longest_side(&self) -> f64 {
        let [width, height] = self.sides();
        width.max(height)
    }
}

/// Где в области искать приметные точки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// Углы рамки вокруг предмета почти всегда занимает фон: берём только овал.
    Object,
    /// Область вся целиком: так смотрят на кадр.
    Whole,
}

impl Reach {
    /// Квадрат расстояния от середины до самой дальней точки, в половинах стороны.
    const fn farthest(self) -> f32 {
        match self {
            Self::Object => 1.0,
            Self::Whole => 2.0,
        }
    }
}

/// Кадр во всех размерах сразу.
pub(crate) struct Pyramid(Buffer);

/// Вид предмета, с которым сравнивают следующие кадры.
pub(crate) struct Memory {
    pyramid: Pyramid,
    points: Buffer,
    /// Места приметных точек. `None` — в клетке нет ничего приметного.
    pub(crate) places: Vec<Option<[f64; 2]>>,
}

/// Где нашлась точка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Found {
    pub(crate) at: [f64; 2],
    /// Похожесть узора: единица — тот же самый, ноль — ничего общего.
    pub(crate) likeness: f32,
    pub(crate) is_inside: bool,
}

pub(crate) struct Eye {
    gpu: Gpu,
    shaders: Shaders,
    size: [u32; 2],
}

impl Eye {
    pub(crate) fn new(gpu: Gpu, size: [u32; 2]) -> Result<Self> {
        Ok(Self {
            shaders: Shaders::build(&gpu)?,
            gpu,
            size,
        })
    }

    /// Стороны кадра в пикселях.
    pub(crate) fn size(&self) -> [f64; 2] {
        self.size.map(f64::from)
    }

    /// Размеры картинки по убыванию.
    fn levels(&self) -> impl Iterator<Item = [u32; 2]> {
        let first = Some(self.size);
        std::iter::successors(first, |size| Some(size.map(|side| (side / 2).max(1))))
            .take(LEVELS as usize)
    }

    /// Готовит кадр к сравнению.
    pub(crate) fn look(&self, picture: &Texture) -> Result<Pyramid> {
        let count: u64 = self
            .levels()
            .map(|[w, h]| u64::from(w) * u64::from(h))
            .sum();
        let pyramid = self.gpu.create_storage(Purpose::Table, count * 4)?;
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Трекинг: кадр");
        for (number, size) in (0u32..).zip(self.levels()) {
            let groups = [size[0].div_ceil(8), size[1].div_ceil(8), 1];
            let mut parameters = words(&self.size);
            let (pipeline, textures): (_, &[&Texture]) = if number == 0 {
                (&self.shaders.luma, &[picture])
            } else {
                parameters.extend(words(&[number, 0]));
                (&self.shaders.shrink, &[])
            };
            recorder.dispatch(&Dispatch {
                pipeline,
                textures,
                buffers: &[&pyramid],
                parameters: &parameters,
                groups,
            })?;
        }
        recorder.end_span(span);
        recorder.submit()?;
        Ok(Pyramid(pyramid))
    }

    /// Запоминает вид предмета: выбирает на нём приметные точки.
    pub(crate) fn memorize(&self, pyramid: Pyramid, area: &Area, reach: Reach) -> Result<Memory> {
        let points = self
            .gpu
            .create_storage(Purpose::Table, POINTS as u64 * 16)?;
        let mut parameters = words(&self.size);
        for pair in [area.center, area.across, area.down] {
            parameters.extend(numbers(pair));
        }
        parameters.extend(numbers([f64::from(reach.farthest()), 0.0]));
        let groups = (GRID as u32).div_ceil(4);
        let bytes = self.answer(
            &Dispatch {
                pipeline: &self.shaders.pick,
                textures: &[],
                buffers: &[&pyramid.0, &points],
                parameters: &parameters,
                groups: [groups, groups, 1],
            },
            &points,
        )?;
        let places = bytes
            .into_iter()
            .map(|[x, y, score, _]| (score > 0.0).then_some([f64::from(x), f64::from(y)]))
            .collect();
        Ok(Memory {
            pyramid,
            points,
            places,
        })
    }

    /// Ищет запомненные точки в кадре. `expected` — куда предмет, скорее всего, сдвинулся и как
    /// наклонился,
    /// `side` — его короткая сторона: от неё зависит, насколько мелкую картинку можно брать.
    /// Ответы стоят в том же порядке, что и [`Memory::places`].
    pub(crate) fn find(
        &self,
        memory: &Memory,
        pyramid: &Pyramid,
        expected: &Projection,
        side: f64,
    ) -> Result<Vec<Found>> {
        let found = self
            .gpu
            .create_storage(Purpose::Table, POINTS as u64 * 16)?;
        let mut parameters = words(&self.size);
        parameters.extend(words(&[coarsest_level(side), 0]));
        for [x, y, whole] in expected.rows() {
            parameters.extend(numbers([x, y]));
            parameters.extend(numbers([whole, 0.0]));
        }
        let answer = self.answer(
            &Dispatch {
                pipeline: &self.shaders.follow,
                textures: &[],
                buffers: &[&memory.pyramid.0, &pyramid.0, &memory.points, &found],
                parameters: &parameters,
                groups: [(POINTS as u32).div_ceil(16), 1, 1],
            },
            &found,
        )?;
        Ok(answer
            .into_iter()
            .map(|[x, y, likeness, inside]| Found {
                at: [f64::from(x), f64::from(y)],
                likeness,
                is_inside: inside > 0.0,
            })
            .collect())
    }

    /// Выполняет один шейдер и ждёт его ответ: по четыре числа на точку.
    fn answer(&self, work: &Dispatch<'_>, result: &Buffer) -> Result<Vec<[f32; 4]>> {
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Трекинг: точки");
        recorder.dispatch(work)?;
        let from = Slice {
            buffer: result,
            offset: 0,
        };
        let download = recorder.download(from, POINTS as u64 * 16)?;
        recorder.end_span(span);
        let submission = recorder.submit()?;
        let bytes = download.read(&self.gpu, submission, PATIENCE)?;
        let (points, _) = bytes.as_chunks::<16>();
        Ok(points
            .iter()
            .map(|point| {
                let (numbers, _) = point.as_chunks::<4>();
                std::array::from_fn(|place| f32::from_le_bytes(numbers[place]))
            })
            .collect())
    }
}

/// Самая мелкая картинка, на которой предмет ещё больше окна.
fn coarsest_level(side: f64) -> u32 {
    let halvings = (side / SMALLEST_OBJECT).max(1.0).log2().floor() as u32;
    halvings.clamp(1, LEVELS - 1)
}

fn words(values: &[u32]) -> Vec<u8> {
    let bytes = values.iter().flat_map(|value| value.to_le_bytes());
    bytes.collect()
}

pub(crate) fn numbers(pair: [f64; 2]) -> impl Iterator<Item = u8> {
    pair.into_iter()
        .flat_map(|value| (value as f32).to_le_bytes())
}
