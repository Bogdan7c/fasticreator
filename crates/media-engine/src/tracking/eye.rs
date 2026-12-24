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
/// Слабее этого узор чистой картинки неотличим от следов сжатия.
const FAINTEST: f32 = 0.0002;
/// А этого — от округления яркости, как мелко ни смотри.
const FAINTEST_OF_ALL: f32 = 0.000_01;
/// Какой узор рисует одно зерно на картинке каждого размера, в квадратах измеренного размаха: сильнее
/// бывает в одном окне из тысячи. На мелких картинках соседние точки зерна похожи друг на друга,
/// поэтому числа растут. Это свойство весов уменьшения, а не вкус. Редкие ложные точки поиску не
/// мешают: вместе они не едут.
const DRAWN_BY_GRAIN: [f32; 4] = [45.0, 125.0, 175.0, 180.0];
/// Точнее этого, в пикселях той картинки, на которой смотрят, место не узнать и без зерна.
const FINEST_PLACE: f64 = 0.1;
/// Зерно любого файла не слабее округления яркости до восьми бит.
const ROUNDING: f32 = 0.0012;
/// Меньше точек — узор есть не везде.
const SPARSE: usize = POINTS / 4;
/// Размеров картинки, от полного до уменьшенного в 32 раза.
const LEVELS: u32 = 6;
/// Предмет на самой мелкой картинке не должен стать меньше этого: окно накрыло бы один фон.
const SMALLEST_OBJECT: f64 = 14.0;
/// Дольше исправная видеокарта один кадр не считает.
const PATIENCE: Duration = Duration::from_secs(20);

struct Shaders {
    luma: ComputePipeline,
    shrink: ComputePipeline,
    grain: ComputePipeline,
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
            grain: build("tracking/grain", include_str!("shaders/grain.wgsl"))?,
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
    sight: Sight,
}

/// На картинке какого размера узор виднее всего.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sight {
    /// Ноль — полный размер, каждый следующий вдвое меньше.
    level: u32,
    /// Слабее этого узор неотличим от зерна.
    faintest: f32,
    /// Размах зерна на этой картинке.
    grain: f32,
    /// Одно и то же место из-за зерна каждый раз выглядит немного иначе, и это прощают.
    pub(crate) forgives_grain: bool,
}

impl Sight {
    /// Чистая картинка: смотрят в полном размере.
    const CLEAR: Self = Self {
        level: 0,
        faintest: FAINTEST,
        grain: 0.0,
        forgives_grain: false,
    };
}

impl Memory {
    pub(crate) const fn sight(&self) -> Sight {
        self.sight
    }
}

/// Приметные точки кадра на картинке одного размера.
struct Picked {
    points: Buffer,
    places: Vec<Option<[f64; 2]>>,
    /// Насколько силён узор каждой точки. Ноль — точки нет.
    strengths: Vec<f32>,
    sight: Sight,
}

impl Picked {
    fn count(&self) -> usize {
        self.places.iter().flatten().count()
    }

    /// Насколько точно все точки вместе скажут, куда сдвинулся кадр. На мелкой картинке зерно слабее
    /// и точек больше, но каждая грубее; побеждает размер, где выигрыш больше потери.
    fn sharpness(&self) -> f64 {
        let grain = f64::from(self.sight.grain.max(ROUNDING));
        let pixel = f64::from(1u32 << self.sight.level);
        let found = self.strengths.iter().filter(|strength| **strength > 0.0);
        found
            .map(|strength| {
                let blur = grain * grain / f64::from(*strength) + FINEST_PLACE * FINEST_PLACE;
                1.0 / (blur * pixel * pixel)
            })
            .sum()
    }

    /// Прямоугольник вокруг найденных точек с запасом в клетку. `None` — точек нет.
    fn area_of_places(&self, size: [f64; 2]) -> Option<Area> {
        let mut places = self.places.iter().flatten();
        let first = *places.next()?;
        let (low, high) = places.fold((first, first), |(low, high), place| {
            (
                [0, 1].map(|axis| low[axis].min(place[axis])),
                [0, 1].map(|axis| high[axis].max(place[axis])),
            )
        });
        let spare = size.map(|side| side / GRID as f64);
        let edge = |axis: usize, place: f64| place.clamp(0.0, size[axis]);
        let low = [0, 1].map(|axis| edge(axis, low[axis] - spare[axis]));
        let high = [0, 1].map(|axis| edge(axis, high[axis] + spare[axis]));
        Some(Area {
            center: [0, 1].map(|axis| f64::midpoint(low[axis], high[axis])),
            across: [(high[0] - low[0]) / 2.0, 0.0],
            down: [0.0, (high[1] - low[1]) / 2.0],
        })
    }

    fn into_memory(self, pyramid: Pyramid) -> Memory {
        Memory {
            pyramid,
            points: self.points,
            places: self.places,
            sight: self.sight,
        }
    }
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
        let picked = self.pick(&pyramid, area, reach, Sight::CLEAR)?;
        Ok(picked.into_memory(pyramid))
    }

    /// Смотрит на тот же запомненный кадр терпимее: сначала прощает зерно, потом берёт картинку всё
    /// мельче, где оно слабее. Точность при этом падает, поэтому просят об этом, только когда кадр
    /// иначе не узнать. `false` — терпимее некуда.
    pub(crate) fn look_past_grain(
        &self,
        memory: &mut Memory,
        area: &Area,
        reach: Reach,
    ) -> Result<bool> {
        let finest = if memory.sight.forgives_grain {
            memory.sight.level as usize + 1
        } else {
            0
        };
        let Some(picked) = self.pick_in_grain(&memory.pyramid, area, reach, finest)? else {
            return Ok(false);
        };
        memory.points = picked.points;
        memory.places = picked.places;
        memory.sight = picked.sight;
        Ok(true)
    }

    /// Приметные точки там, где место кадра видно точнее всего. Размеры крупнее `finest` не смотрят.
    /// `None` — таких мелких картинок нет.
    fn pick_in_grain(
        &self,
        pyramid: &Pyramid,
        area: &Area,
        reach: Reach,
        finest: usize,
    ) -> Result<Option<Picked>> {
        let best = self.sharpest(pyramid, area, reach, finest)?;
        // Узор занимает одно место, а вокруг пусто: сетку стягивают к нему, и точек становится
        // больше.
        if let Some(sparse) = best.as_ref().filter(|best| best.count() < SPARSE)
            && let Some(narrow) = sparse.area_of_places(self.size())
        {
            let closer = self.pick(pyramid, &narrow, reach, sparse.sight)?;
            if closer.count() > sparse.count() {
                return Ok(Some(closer));
            }
        }
        Ok(best)
    }

    /// Точки на картинке того размера, который точнее скажет, куда сдвинулся кадр.
    fn sharpest(
        &self,
        pyramid: &Pyramid,
        area: &Area,
        reach: Reach,
        finest: usize,
    ) -> Result<Option<Picked>> {
        let mut best: Option<Picked> = None;
        for (level, drawn) in (0..).zip(DRAWN_BY_GRAIN).skip(finest) {
            let grain = self.grain(pyramid, level)?;
            let sight = Sight {
                level,
                faintest: (drawn * grain * grain).max(FAINTEST_OF_ALL),
                grain,
                forgives_grain: true,
            };
            let picked = self.pick(pyramid, area, reach, sight)?;
            let is_better = best
                .as_ref()
                .is_none_or(|best| picked.sharpness() > best.sharpness());
            if is_better {
                best = Some(picked);
            }
        }
        Ok(best)
    }

    /// Размах зерна на картинке этого размера. Берут самую спокойную четверть кадра: в остальной
    /// за зерно сошёл бы мелкий узор.
    fn grain(&self, pyramid: &Pyramid, level: u32) -> Result<f32> {
        let cells = self
            .gpu
            .create_storage(Purpose::Table, POINTS as u64 * 16)?;
        let mut parameters = words(&self.size);
        parameters.extend(words(&[level, 0]));
        let groups = (GRID as u32).div_ceil(4);
        let answer = self.answer(
            &Dispatch {
                pipeline: &self.shaders.grain,
                textures: &[],
                buffers: &[&pyramid.0, &cells],
                parameters: &parameters,
                groups: [groups, groups, 1],
            },
            &cells,
        )?;
        let mut sizes: Vec<f32> = answer.into_iter().map(|[size, ..]| size).collect();
        sizes.sort_by(f32::total_cmp);
        Ok(sizes.get(sizes.len() / 4).copied().unwrap_or_default())
    }

    fn pick(&self, pyramid: &Pyramid, area: &Area, reach: Reach, sight: Sight) -> Result<Picked> {
        let points = self
            .gpu
            .create_storage(Purpose::Table, POINTS as u64 * 16)?;
        let mut parameters = words(&self.size);
        for pair in [area.center, area.across, area.down] {
            parameters.extend(numbers(pair));
        }
        parameters.extend(numbers([
            f64::from(reach.farthest()),
            f64::from(sight.faintest),
        ]));
        parameters.extend(words(&[sight.level, 0]));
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
        let strengths = bytes.iter().map(|[_, _, score, _]| *score).collect();
        let places = bytes
            .into_iter()
            .map(|[x, y, score, _]| (score > 0.0).then_some([f64::from(x), f64::from(y)]))
            .collect();
        Ok(Picked {
            strengths,
            points,
            places,
            sight,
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
        let finest = memory.sight.level;
        parameters.extend(words(&[coarsest_level(side).max(finest), finest]));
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
