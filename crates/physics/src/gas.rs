//! Газ: дым и огонь. Живёт в видеопамяти на двух сетках: на крупной — скорость воздуха, на вдвое мелкой — копоть и жар.
//!
//! Процессор говорит, откуда газ идёт и какой он. Где он сейчас, процессор не знает: картинка уходит на ту же ленту
//! ([`crate::Reel`]), и рисование читает её там.
use crate::{
    Basin, Hold, PhysicsError, Result,
    near::{self, Around},
    solver::{Setup, whole},
    world::State,
};
use bytemuck::{Pod, Zeroable, bytes_of};
use gpu::{Buffer, Computation, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose};
use std::cell::Cell;

const GAS: &str = concat!(
    include_str!("shaders/gas.wgsl"),
    include_str!("shaders/near.wgsl"),
    include_str!("shaders/bodies.wgsl"),
    include_str!("shaders/shape.wgsl"),
);

/// Длина шага. То же число — `DT` в шейдере.
const DT: f32 = 1.0 / crate::STEPS_PER_SECOND as f32;
/// Так шейдер узнаёт, что тела нет: `NOBODY`.
const NOBODY: u32 = u32::MAX;
const SIDE: u32 = 8;
const GROUP: u32 = 64;
/// Этажей у решателя давления: верхний в 32 раза крупнее нижнего. Стороны сетки обязаны делиться на это нацело.
const FLOORS: u32 = 6;
/// Сколько раз решатель проходит этажи снизу вверх и обратно, и сколько раз по дороге обходит клетки.
const ROUNDS: u32 = 2;
const RELAXES: u32 = 2;
const TOP_RELAXES: u32 = 8;

/// Где живёт газ мира.
#[derive(Clone, Debug, PartialEq)]
pub struct Air {
    /// Левый верхний угол сетки и сторона её клетки, в единицах расчёта.
    pub corner: [f32; 2],
    pub cell: f32,
    /// Клеток в ряду и рядов. Обе стороны кратны [`Air::TOGETHER`].
    pub size: [u32; 2],
    /// Какие клетки попадают на ленту: первая и сколько их. Остальные за краем кадра. Число в ряду чётное.
    pub shown: [[u32; 2]; 2],
    /// Чей дым: по клипу на слой. По клипу решают, сквозь что он проходит.
    pub clips: Vec<usize>,
}

essence::essence! {
    struct Air { corner, cell, size, shown, clips }
}

/// Дым одного клипа на одном шаге. Длины — в единицах расчёта, время — в секундах.
#[derive(Clone, Debug, PartialEq)]
pub struct Gas {
    /// Каких краёв кадра касается: низ, верх, лево, право.
    pub edges: [bool; 4],
    pub source: GasSource,
    /// Где источник в начале и в конце шага и во сколько раз он больше.
    pub stands: [Hold; 2],
    pub sizes: [f32; 2],
    /// Тело, на котором источник стоит. Отпущенное едет само, и где оно, знает только расчёт: места `stands` тогда не в счёт.
    pub carrier: Option<usize>,
    /// До какой густоты и жара источник наполняет своё место. Единица — обычный дым и самое жаркое пламя. Ноль — он закрыт.
    pub soot: f32,
    pub heat: f32,
    /// С каким ускорением жар поднимает воздух и копоть тянет его вниз при обычной тяжести.
    pub rise: f32,
    pub sink: f32,
    /// Сила завихрений: единица — обычный дым.
    pub swirl: f32,
    /// За сколько секунд копоти остаётся вдвое меньше.
    pub lasts: f32,
    /// Сколько жара уходит за секунду.
    pub cools: f32,
    /// Сколько копоти даёт остывающее пламя.
    pub fumes: f32,
    /// Насколько пламя раздвигает воздух, долей за секунду.
    pub swells: f32,
    /// Насколько газ слушается ветра.
    pub windage: f32,
    pub burns: bool,
    /// Через сколько секунд снова загорится то, что залило водой или засыпало. `None` — его ничто не сбивает.
    pub relights: Option<f32>,
    /// Другое число — другой узор.
    pub seed: u32,
    /// Дыма больше нет.
    pub is_gone: bool,
}

essence::essence! {
    struct Gas {
        edges, source, stands, sizes, carrier, soot, heat, rise, sink, swirl, lasts, cools, fumes,
        swells, windage, burns, relights, seed, is_gone,
    }
}

/// Откуда идёт дым.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GasSource {
    /// Круглое сопло: ширина и скорость.
    Spout { width: f32, speed: f32 },
    /// Прямоугольник с такими сторонами.
    Box { sides: [f32; 2] },
    /// Форма предмета вместе с тонкой каймой вокруг.
    Form { form: usize },
}

essence::essence! {
    enum GasSource { Spout { width, speed }, Box { sides }, Form { form } }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GasRecord {
    clip: u32,
    edges: u32,
    origin: u32,
    form: u32,
    from: [f32; 4],
    to: [f32; 4],
    spout: [f32; 2],
    half: [f32; 2],
    soot: f32,
    heat: f32,
    rise: f32,
    sink: f32,
    swirl: f32,
    keeps: f32,
    cools: f32,
    fumes: f32,
    swells: f32,
    windage: f32,
    burns: u32,
    is_gone: u32,
    seed: u32,
    carrier: u32,
    is_quenched: u32,
    relights: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Order {
    step: u32,
    moments: u32,
    words: u32,
    bodies: u32,
    gases: u32,
    told: u32,
    width: u32,
    height: u32,
    corner: [f32; 2],
    cell: f32,
    age: f32,
    shown: [u32; 4],
    floor: [u32; 4],
    basin: [f32; 4],
    basin_size: [u32; 4],
}

impl Air {
    /// Стороны сетки кратны этому числу: решатель давления укрупняет её вдвое, пока не останется несколько клеток.
    pub const TOGETHER: u32 = 1 << (FLOORS - 1);
    /// Во сколько раз сетка дыма подробнее сетки воздуха.
    pub const FINER: u32 = 2;

    const fn nodes(&self) -> u64 {
        self.size[0] as u64 * self.size[1] as u64
    }

    /// Клеток дыма во всех слоях.
    fn smoke(&self) -> u64 {
        self.nodes() * u64::from(Self::FINER * Self::FINER) * self.clips.len() as u64
    }

    /// Чисел на ленте после одного шага: по две клетки в числе.
    pub fn words(&self) -> usize {
        let [width, height] = self.shown[1];
        (width / 2 * height) as usize * self.clips.len()
    }

    fn is_sound(&self) -> bool {
        let is_whole = |side: &u32| *side > 0 && side.is_multiple_of(Self::TOGETHER);
        let fits = |axis: usize| {
            let [first, count] = [self.shown[0][axis], self.shown[1][axis]];
            count > 0 && first + count <= self.size[axis] * Self::FINER
        };
        self.cell > 0.0
            && self.size.iter().all(is_whole)
            && [0, 1].into_iter().all(fits)
            && self.shown[1][0].is_multiple_of(2)
            && !self.clips.is_empty()
    }

    fn record(&self, gas: &Gas, layer: usize) -> GasRecord {
        let [from, to] = [0, 1].map(|end| {
            let Hold { place, turn } = gas.stands[end];
            [place[0], place[1], turn, gas.sizes[end].max(0.01)]
        });
        let mut record = GasRecord {
            clip: self.clips[layer] as u32,
            edges: (0..4).map(|edge| u32::from(gas.edges[edge]) << edge).sum(),
            from,
            to,
            soot: gas.soot.max(0.0),
            heat: gas.heat.max(0.0),
            rise: gas.rise,
            sink: gas.sink,
            swirl: gas.swirl.max(0.0),
            keeps: 0.5_f32.powf(DT / gas.lasts.max(DT)),
            cools: gas.cools.max(0.0) * DT,
            fumes: gas.fumes.max(0.0),
            swells: gas.swells,
            windage: gas.windage.max(0.0),
            burns: u32::from(gas.burns),
            is_gone: u32::from(gas.is_gone),
            seed: gas.seed,
            carrier: gas.carrier.map_or(NOBODY, |body| body as u32),
            is_quenched: u32::from(gas.relights.is_some()),
            relights: gas.relights.unwrap_or_default().max(0.0),
            ..GasRecord::zeroed()
        };
        match gas.source {
            GasSource::Spout { width, speed } => record.spout = [width, speed],
            GasSource::Box { sides } => {
                record.origin = 1;
                record.half = sides.map(|side| side * 0.5);
            }
            GasSource::Form { form } => {
                record.origin = 2;
                record.form = form as u32;
            }
        }
        record
    }

    /// Записи всех слоёв на отрезке шагов. Ошибка — шаг собран не для этого мира.
    pub(crate) fn records(
        &self,
        steps: &[crate::Step],
        (forms, bodies): (usize, usize),
    ) -> Result<Vec<u8>> {
        let mut records: Vec<GasRecord> = Vec::with_capacity(steps.len() * self.clips.len());
        for step in steps {
            let has_forms = step.gases.iter().all(|gas| match gas.source {
                GasSource::Form { form } => form < forms,
                _ => true,
            });
            let mut carriers = step.gases.iter().filter_map(|gas| gas.carrier);
            let has_carriers = carriers.all(|body| body < bodies);
            if step.gases.len() != self.clips.len() || !has_forms || !has_carriers {
                return Err(PhysicsError::Mismatch("дыму не досталось места".into()));
            }
            let own = step.gases.iter().enumerate();
            records.extend(own.map(|(layer, gas)| self.record(gas, layer)));
        }
        Ok(bytemuck::cast_slice(&records).to_vec())
    }
}

/// Проходы в том порядке, в котором их перечисляет [`Tools::ENTRIES`].
#[derive(Clone, Copy)]
enum Pass {
    Around,
    WallUp,
    CarryAir,
    MendAir,
    SettleAir,
    Feel,
    Stir,
    Gather,
    Relax,
    Climb,
    Descend,
    Release,
    CarryGas,
    Breathe,
    Tell,
}

/// Собранные проходы газа.
pub(crate) struct Tools([ComputePipeline; 15]);

impl Tools {
    const ENTRIES: [&str; 15] = [
        "around",
        "wall_up",
        "carry_air",
        "mend_air",
        "settle_air",
        "feel",
        "stir",
        "gather",
        "relax",
        "climb",
        "descend",
        "release",
        "carry_gas",
        "breathe",
        "tell",
    ];

    pub(crate) fn build(gpu: &Gpu) -> Result<Self> {
        let pipeline = |entry: &&str| {
            gpu.create_compute_pipeline(&ComputeSpec {
                label: "gas.wgsl",
                wgsl: GAS,
                entry,
            })
        };
        let passes = Self::ENTRIES.iter().map(pipeline);
        let passes: Vec<_> = passes.collect::<std::result::Result<_, _>>()?;
        let passes = passes
            .try_into()
            .map_err(|_| PhysicsError::Mismatch("проходов не столько, сколько имён".into()))?;
        Ok(Self(passes))
    }
}

/// Газ мира в видеопамяти.
pub(crate) struct Haze {
    air: Air,
    bodies: usize,
    before: Buffer,
    near: Buffer,
    gates: Buffer,
    felt: Buffer,
    floors: Buffer,
    /// Скорость воздуха и дым: какие они сейчас и место для следующих, и ещё место для дыма, который принёс воздух.
    winds: [Buffer; 2],
    smokes: [Buffer; 2],
    carried: Buffer,
    /// Когда каждую клетку дыма последний раз залило.
    soaked: Buffer,
    /// Вместо сетки вещества там, где вещества нет.
    dry: Buffer,
    /// Который из двух буферов — нынешний. Меняется после каждого записанного шага, а сам расчёт при этом только читают.
    now: Cell<usize>,
}

/// Состояние газа после какого-то шага.
#[derive(Clone)]
pub(crate) struct KeptGas {
    wind: Buffer,
    smoke: Buffer,
    soaked: Buffer,
}

impl KeptGas {
    pub(crate) fn bytes(&self) -> u64 {
        self.wind.size() + self.smoke.size() + self.soaked.size()
    }
}

/// Вещество, которое уже прошло этот шаг: огонь смотрит, не залило ли его.
#[derive(Clone, Copy)]
pub(crate) struct Settled<'a> {
    pub(crate) basin: &'a Basin,
    /// Скорость и масса в каждом узле сетки.
    pub(crate) nodes: &'a Buffer,
}

/// Какой шаг считают.
#[derive(Clone, Copy)]
pub(crate) struct At {
    pub(crate) step: u32,
    pub(crate) told: u32,
    pub(crate) moments: u32,
    pub(crate) words: u32,
    /// Номер шага от начала мира.
    pub(crate) age: f32,
}

impl Haze {
    /// `None` — газа в мире нет.
    pub(crate) fn new(gpu: &Gpu, setup: &Setup<'_>) -> Result<Option<Self>> {
        let Some(air) = &setup.air else {
            return Ok(None);
        };
        if !air.is_sound() {
            return Err(PhysicsError::Mismatch("дыму негде поместиться".into()));
        }
        let storage = |bytes: u64| gpu.create_storage(Purpose::Simulation, bytes);
        let (nodes, smoke) = (air.nodes(), air.smoke());
        // Все этажи вместе — на треть больше нижнего.
        let floors: u64 = (0..FLOORS).map(|floor| nodes >> (2 * floor)).sum();
        Ok(Some(Self {
            before: storage(setup.bodies.len() as u64 * size_of::<State>() as u64)?,
            near: storage(near::bytes(air.size))?,
            gates: storage(nodes * 16)?,
            felt: storage(nodes * 16)?,
            floors: storage(floors * 16)?,
            winds: [storage(nodes * 8)?, storage(nodes * 8)?],
            smokes: [storage(smoke * 8)?, storage(smoke * 8)?],
            carried: storage(smoke * 8)?,
            soaked: storage(smoke * 4)?,
            dry: storage(16)?,
            now: Cell::new(0),
            air: air.clone(),
            bodies: setup.bodies.len(),
        }))
    }

    pub(crate) const fn air(&self) -> &Air {
        &self.air
    }

    pub(crate) fn keep(&self, gpu: &Gpu, work: &mut Computation) -> Result<KeptGas> {
        let mut copied = |from: &Buffer| -> Result<Buffer> {
            let kept = gpu.create_storage(Purpose::Simulation, from.size())?;
            work.copy(whole(from), whole(&kept), from.size())?;
            Ok(kept)
        };
        Ok(KeptGas {
            wind: copied(&self.winds[self.now.get()])?,
            smoke: copied(&self.smokes[self.now.get()])?,
            soaked: copied(&self.soaked)?,
        })
    }

    /// Возвращает газ к снимку. `None` — воздух ещё пуст и стоит.
    pub(crate) fn rewind(&self, work: &mut Computation, to: Option<&KeptGas>) -> Result<()> {
        let [wind, smoke] = [&self.winds[self.now.get()], &self.smokes[self.now.get()]];
        match to {
            Some(kept) => {
                work.copy(whole(&kept.wind), whole(wind), wind.size())?;
                work.copy(whole(&kept.smoke), whole(smoke), smoke.size())?;
                work.copy(whole(&kept.soaked), whole(&self.soaked), self.soaked.size())?;
            }
            None => {
                work.clear(wind);
                work.clear(smoke);
                work.clear(&self.soaked);
            }
        }
        Ok(())
    }

    /// Запоминает, где тела стояли до шага.
    pub(crate) fn before(&self, work: &mut Computation, states: &Buffer) -> Result<()> {
        Ok(work.copy(whole(states), whole(&self.before), self.before.size())?)
    }

    /// Проходит шаг: тела свой уже прошли.
    pub(crate) fn after(
        &self,
        work: &mut Computation,
        tools: &Tools,
        around: &Around<'_>,
        (records, tape): (&Buffer, &Buffer),
        matter: Option<Settled<'_>>,
        at: At,
    ) -> Result<()> {
        let (basin, basin_size) = matter.map_or(([0.0; 4], [0; 4]), |own| {
            let Basin {
                corner, cell, size, ..
            } = own.basin;
            ([corner[0], corner[1], *cell, 0.0], [size[0], size[1], 0, 0])
        });
        let matter = matter.map_or(&self.dry, |own| own.nodes);
        let [width, height] = self.air.size;
        let [first, count] = self.air.shown;
        for stroke in self.strokes() {
            let now = self.now.get();
            let (wind, smoke) = match stroke.swapped {
                Swapped::Nothing => (now, now),
                Swapped::Wind => (1 - now, now),
                Swapped::Both => (1 - now, 1 - now),
            };
            let order = Order {
                step: at.step,
                moments: at.moments,
                words: at.words,
                bodies: self.bodies as u32,
                gases: self.air.clips.len() as u32,
                told: at.told,
                width,
                height,
                corner: self.air.corner,
                cell: self.air.cell,
                age: at.age,
                shown: [first[0], first[1], count[0], count[1]],
                floor: stroke.floor,
                basin,
                basin_size,
            };
            work.dispatch(&Dispatch {
                pipeline: &tools.0[stroke.pass as usize],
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
                    &self.gates,
                    &self.winds[1 - wind],
                    &self.winds[wind],
                    &self.smokes[smoke],
                    &self.carried,
                    &self.felt,
                    &self.floors,
                    tape,
                    &self.smokes[1 - smoke],
                    matter,
                    &self.soaked,
                ],
                parameters: bytes_of(&order),
                groups: stroke.groups,
            })?;
        }
        self.now.set(1 - self.now.get());
        Ok(())
    }

    /// Все проходы одного шага по порядку.
    fn strokes(&self) -> Vec<Stroke> {
        let layers = self.air.clips.len() as u32;
        let over = |[wide, high]: [u32; 2], layers: u32| {
            [wide.div_ceil(SIDE), high.div_ceil(SIDE), layers]
        };
        let own = |pass: Pass, swapped: Swapped, groups: [u32; 3]| Stroke {
            pass,
            swapped,
            floor: [0; 4],
            groups,
        };
        let coarse = over(self.air.size, 1);
        let fine = over(self.air.size.map(|side| side * Air::FINER), layers);
        let tiles = near::tiles(self.air.size).div_ceil(GROUP);
        let mut strokes = vec![own(Pass::Around, Swapped::Nothing, [tiles, 1, 1])];
        let before = [
            Pass::WallUp,
            Pass::CarryAir,
            Pass::MendAir,
            Pass::SettleAir,
            Pass::Feel,
            Pass::Stir,
            Pass::Gather,
        ];
        strokes.extend(before.map(|pass| own(pass, Swapped::Nothing, coarse)));
        for _ in 0..ROUNDS {
            strokes.extend(self.round());
        }
        strokes.push(own(Pass::Release, Swapped::Nothing, coarse));
        strokes.push(own(Pass::CarryGas, Swapped::Wind, fine));
        strokes.push(own(Pass::Breathe, Swapped::Wind, fine));
        let [wide, high] = self.air.shown[1];
        strokes.push(own(
            Pass::Tell,
            Swapped::Both,
            over([wide / 2, high], layers),
        ));
        strokes
    }

    /// Один подъём решателя давления по этажам и спуск обратно.
    fn round(&self) -> Vec<Stroke> {
        let floors = floors_of(self.air.size);
        let stroke =
            |pass: Pass, [wide, high, first]: [u32; 3], color: u32, divided: [u32; 2]| Stroke {
                pass,
                swapped: Swapped::Nothing,
                floor: [wide, high, first, color],
                groups: [
                    wide.div_ceil(divided[0] * SIDE),
                    high.div_ceil(divided[1] * SIDE),
                    1,
                ],
            };
        // Клетки одного цвета — половина ряда.
        let relaxed = |floor: [u32; 3], times: u32| {
            (0..times * 2).map(move |time| stroke(Pass::Relax, floor, time % 2, [2, 1]))
        };
        let (top, lower) = (floors[floors.len() - 1], &floors[..floors.len() - 1]);
        let mut strokes = Vec::new();
        for floor in lower {
            strokes.extend(relaxed(*floor, RELAXES));
            strokes.push(stroke(Pass::Climb, *floor, 0, [2, 2]));
        }
        strokes.extend(relaxed(top, TOP_RELAXES));
        for floor in lower.iter().rev() {
            strokes.push(stroke(Pass::Descend, *floor, 0, [1, 1]));
            strokes.extend(relaxed(*floor, RELAXES));
        }
        strokes
    }
}

/// Один проход шага.
#[derive(Clone, Copy)]
struct Stroke {
    pass: Pass,
    swapped: Swapped,
    /// Этаж решателя: ширина, высота, где начинается и какого цвета клетки.
    floor: [u32; 4],
    groups: [u32; 3],
}

/// Что на этом проходе уже новое.
#[derive(Clone, Copy)]
enum Swapped {
    Nothing,
    Wind,
    Both,
}

/// Этажи решателя: ширина, высота и где этаж начинается.
fn floors_of([width, height]: [u32; 2]) -> Vec<[u32; 3]> {
    let mut first = 0;
    let floors = (0..FLOORS).map(|floor| {
        let own = [width >> floor, height >> floor, first];
        first += own[0] * own[1];
        own
    });
    floors.collect()
}
