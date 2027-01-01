//! Круги на воде: поверхность, на которую смотрят сверху. Живёт в видеопамяти, на сетке высот.
//!
//! Процессор говорит, где и как часто капает и какая вода. Где сейчас волны, он не знает: высоты уходят на ту же ленту
//! ([`crate::Reel`]), и рисование читает их там.
use crate::{
    PhysicsError, Result,
    gas::At,
    near::{self, Around},
    solver::{Setup, whole},
    world::State,
};
use bytemuck::{Pod, Zeroable, bytes_of};
use gpu::{Buffer, Computation, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose};
use std::cell::Cell;

const POND: &str = concat!(
    include_str!("shaders/pond.wgsl"),
    include_str!("shaders/near.wgsl"),
    include_str!("shaders/bodies.wgsl"),
    include_str!("shaders/shape.wgsl"),
);

/// Длина шага. То же число — `DT` в шейдере.
const DT: f32 = 1.0 / crate::STEPS_PER_SECOND as f32;
const SIDE: u32 = 8;
const GROUP: u32 = 64;
/// Какую часть клетки волна проходит за одно качание. На целой клетке расчёт уже взрывается.
const STRIDE: f32 = 0.6;
/// Больше качаний за шаг не делают: самая быстрая волна просто идёт медленнее, чем просили.
const MOST_SWAYS: f32 = 24.0;

/// Где живут волны мира.
#[derive(Clone, Debug, PartialEq)]
pub struct Pond {
    /// Левый верхний угол сетки и сторона её клетки, в единицах расчёта.
    pub corner: [f32; 2],
    pub cell: f32,
    /// Клеток в ряду и рядов.
    pub size: [u32; 2],
    /// Какие клетки в кадре: первая и сколько их. Остальные нужны, чтобы волна за краем угасла. Число в ряду чётное.
    pub shown: [[u32; 2]; 2],
    /// Чья вода: по клипу на слой. По клипу решают, какие тела она замечает.
    pub clips: Vec<usize>,
}

essence::essence! {
    struct Pond { corner, cell, size, shown, clips }
}

/// Вода одного клипа на одном шаге. Длины — в единицах расчёта, время — в секундах.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ripples {
    /// От каких краёв кадра волна отражается: низ, верх, лево, право.
    pub edges: [bool; 4],
    pub drops: Drops,
    /// С какой скоростью волна бежит.
    pub speed: f32,
    /// За сколько секунд она становится вдвое слабее.
    pub lasts: f32,
    /// Насколько сильно её гонят тела. Единица — вода поднимается на столько, на сколько подвинулся край.
    pub pushes: f32,
    /// Останавливают ли её тела.
    pub banks: Banks,
    pub is_gone: bool,
}

essence::essence! {
    struct Ripples { edges, drops, speed, lasts, pushes, banks, is_gone }
}

/// Чем тело служит волне.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Banks {
    /// Берегом: волна от него отражается и обходит кругом.
    Stop,
    /// Ничем: волна проходит под ним.
    Pass,
}

essence::essence! {
    enum Banks { Stop, Pass }
}

/// Капли: куда и как часто они падают.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drops {
    /// Середина и стороны места, куда они падают. Нулевые стороны — все в одну точку.
    pub place: [f32; 2],
    pub turn: f32,
    pub sides: [f32; 2],
    /// Сколько их упало к началу и к концу шага.
    pub fallen: [f32; 2],
    /// Сколько их падает в секунду.
    pub pace: f32,
    /// Сколько кругов расходится от каждой.
    pub rings: u32,
    pub radius: f32,
    /// Насколько глубокую ямку оставляет капля.
    pub depth: f32,
    /// Ноль — падают ровно через равное время и одинаковые, единица — вразнобой, как дождь.
    pub uneven: f32,
    /// Другое число — другой дождь.
    pub seed: u32,
}

essence::essence! {
    struct Drops { place, turn, sides, fallen, pace, rings, radius, depth, uneven, seed }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RipplesRecord {
    clip: u32,
    edges: u32,
    is_banked: u32,
    is_gone: u32,
    place: [f32; 2],
    half: [f32; 2],
    turn: f32,
    radius: f32,
    depth: f32,
    uneven: f32,
    fallen: [f32; 2],
    speed: f32,
    keeps: f32,
    pushes: f32,
    seed: u32,
    pace: f32,
    rings: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Order {
    step: u32,
    moments: u32,
    words: u32,
    bodies: u32,
    layers: u32,
    told: u32,
    width: u32,
    height: u32,
    corner: [f32; 2],
    cell: f32,
    sway: u32,
    shown: [u32; 4],
    sways: u32,
    unused: [u32; 3],
}

impl Pond {
    /// Выше и ниже этого вода не поднимается, единиц расчёта. То же число — в шейдере.
    pub const HIGHEST: f32 = 2.0;

    /// Клеток во всех слоях.
    fn nodes(&self) -> u64 {
        u64::from(self.size[0]) * u64::from(self.size[1]) * self.clips.len() as u64
    }

    /// Чисел на ленте после одного шага: по две клетки в числе.
    pub fn words(&self) -> usize {
        let [width, height] = self.shown[1];
        (width / 2 * height) as usize * self.clips.len()
    }

    fn is_sound(&self) -> bool {
        let fits = |axis: usize| {
            let [first, count] = [self.shown[0][axis], self.shown[1][axis]];
            count > 0 && first + count <= self.size[axis]
        };
        self.cell > 0.0
            && [0, 1].into_iter().all(fits)
            && self.shown[1][0].is_multiple_of(2)
            && !self.clips.is_empty()
    }

    fn record(&self, own: &Ripples, layer: usize) -> RipplesRecord {
        let drops = &own.drops;
        RipplesRecord {
            clip: self.clips[layer] as u32,
            edges: (0..4).map(|edge| u32::from(own.edges[edge]) << edge).sum(),
            is_banked: u32::from(own.banks == Banks::Stop),
            is_gone: u32::from(own.is_gone),
            place: drops.place,
            half: drops.sides.map(|side| side * 0.5),
            turn: drops.turn,
            // Капля мельче двух клеток на сетке не видна: волна от неё рассыпалась бы в шум.
            radius: drops.radius.max(self.cell * 2.0),
            depth: drops.depth.max(0.0),
            uneven: drops.uneven.clamp(0.0, 1.0),
            fallen: drops.fallen,
            speed: own.speed.clamp(0.0, self.fastest()),
            keeps: 0.5_f32.powf(DT / own.lasts.max(DT)),
            pushes: own.pushes,
            seed: drops.seed,
            pace: drops.pace.max(0.0),
            rings: drops.rings.max(1) as f32,
        }
    }

    /// Быстрее на этой сетке волна не побежит.
    fn fastest(&self) -> f32 {
        MOST_SWAYS * STRIDE * self.cell / DT
    }

    /// Во сколько приёмов считать шаг, чтобы волна не перепрыгивала клетки.
    pub(crate) fn sways(&self, step: &crate::Step) -> u32 {
        let speeds = step.ripples.iter().map(|own| own.speed);
        let fastest = speeds.fold(0.0, f32::max).min(self.fastest());
        (fastest * DT / (STRIDE * self.cell)).ceil().max(1.0) as u32
    }

    /// Записи всех слоёв на отрезке шагов. Ошибка — шаг собран не для этого мира.
    pub(crate) fn records(&self, steps: &[crate::Step]) -> Result<Vec<u8>> {
        let mut records: Vec<RipplesRecord> = Vec::with_capacity(steps.len() * self.clips.len());
        for step in steps {
            if step.ripples.len() != self.clips.len() {
                return Err(PhysicsError::Mismatch("волнам не досталось места".into()));
            }
            let own = step.ripples.iter().enumerate();
            records.extend(own.map(|(layer, own)| self.record(own, layer)));
        }
        Ok(bytemuck::cast_slice(&records).to_vec())
    }
}

/// Собранные проходы воды.
pub(crate) struct Tools {
    around: ComputePipeline,
    bank: ComputePipeline,
    sway: ComputePipeline,
    tell: ComputePipeline,
}

impl Tools {
    pub(crate) fn build(gpu: &Gpu) -> Result<Self> {
        let pipeline = |entry| {
            gpu.create_compute_pipeline(&ComputeSpec {
                label: "pond.wgsl",
                wgsl: POND,
                entry,
            })
        };
        Ok(Self {
            around: pipeline("around")?,
            bank: pipeline("bank")?,
            sway: pipeline("sway")?,
            tell: pipeline("tell")?,
        })
    }
}

/// Вода мира в видеопамяти.
pub(crate) struct Waves {
    pond: Pond,
    bodies: usize,
    before: Buffer,
    near: Buffer,
    banks: Buffer,
    /// Высоты: какие они сейчас и место для следующих.
    water: [Buffer; 2],
    /// Который из двух буферов — нынешний.
    now: Cell<usize>,
}

impl Waves {
    /// `None` — волн в мире нет.
    pub(crate) fn new(gpu: &Gpu, setup: &Setup<'_>) -> Result<Option<Self>> {
        let Some(pond) = &setup.pond else {
            return Ok(None);
        };
        if !pond.is_sound() {
            return Err(PhysicsError::Mismatch("волнам негде поместиться".into()));
        }
        let storage = |bytes: u64| gpu.create_storage(Purpose::Simulation, bytes);
        let bytes = pond.nodes() * 8;
        Ok(Some(Self {
            before: storage((setup.bodies.len().max(1) * size_of::<State>()) as u64)?,
            near: storage(near::bytes(pond.size))?,
            banks: storage(bytes)?,
            water: [storage(bytes)?, storage(bytes)?],
            now: Cell::new(0),
            pond: pond.clone(),
            bodies: setup.bodies.len(),
        }))
    }

    pub(crate) const fn pond(&self) -> &Pond {
        &self.pond
    }

    pub(crate) fn keep(&self, gpu: &Gpu, work: &mut Computation) -> Result<Buffer> {
        let water = &self.water[self.now.get()];
        let kept = gpu.create_storage(Purpose::Simulation, water.size())?;
        work.copy(whole(water), whole(&kept), water.size())?;
        Ok(kept)
    }

    /// Возвращает воду к снимку. `None` — она ещё гладкая.
    pub(crate) fn rewind(&self, work: &mut Computation, to: Option<&Buffer>) -> Result<()> {
        let water = &self.water[self.now.get()];
        match to {
            Some(kept) => work.copy(whole(kept), whole(water), water.size())?,
            None => work.clear(water),
        }
        Ok(())
    }

    /// Запоминает, где тела стояли до шага.
    pub(crate) fn before(&self, work: &mut Computation, states: &Buffer) -> Result<()> {
        let bytes = self.before.size().min(states.size());
        Ok(work.copy(whole(states), whole(&self.before), bytes)?)
    }

    /// Проходит шаг: тела свой уже прошли. `sways` — во сколько приёмов.
    pub(crate) fn after(
        &self,
        work: &mut Computation,
        tools: &Tools,
        around: &Around<'_>,
        (records, tape): (&Buffer, &Buffer),
        (at, sways): (At, u32),
    ) -> Result<()> {
        let layers = self.pond.clips.len() as u32;
        let [first, count] = self.pond.shown;
        let whole_grid = self.pond.size.map(|side| side.div_ceil(SIDE));
        let whole_grid = [whole_grid[0], whole_grid[1], layers];
        let tiles = [near::tiles(self.pond.size).div_ceil(GROUP), 1, 1];
        let told = [
            (count[0] / 2).div_ceil(SIDE),
            count[1].div_ceil(SIDE),
            layers,
        ];
        let mut strokes = vec![(&tools.around, 0, tiles), (&tools.bank, 0, whole_grid)];
        strokes.extend((0..sways).map(|sway| (&tools.sway, sway, whole_grid)));
        let swayed = strokes.len();
        strokes.push((&tools.tell, 0, told));
        for (number, (pipeline, sway, groups)) in strokes.into_iter().enumerate() {
            let now = self.now.get();
            let order = Order {
                step: at.step,
                moments: at.moments,
                words: at.words,
                bodies: self.bodies as u32,
                layers,
                told: at.told,
                width: self.pond.size[0],
                height: self.pond.size[1],
                corner: self.pond.corner,
                cell: self.pond.cell,
                sway,
                shown: [first[0], first[1], count[0], count[1]],
                sways,
                unused: [0; 3],
            };
            work.dispatch(&Dispatch {
                pipeline,
                textures: &[],
                buffers: &[
                    around.forms,
                    around.fields,
                    around.cells,
                    around.bodies,
                    around.steps,
                    around.moments,
                    around.strangers,
                    around.fates,
                    around.states,
                    &self.before,
                    records,
                    &self.near,
                    &self.banks,
                    &self.water[now],
                    &self.water[1 - now],
                    tape,
                ],
                parameters: bytes_of(&order),
                groups,
            })?;
            if (2..swayed).contains(&number) {
                self.now.set(1 - now);
            }
        }
        Ok(())
    }
}
