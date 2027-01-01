//! Вещество: вода, желе, снег, песок. Крупинки живут в видеопамяти рядом с телами и толкаются с ними в обе стороны.
//!
//! Процессор говорит, сколько крупинок появляется на шаге, откуда и какие у вещества свойства. Где каждая из них, он не знает:
//! места уходят на ту же ленту ([`crate::Reel`]), и рисование читает их там.
use crate::{
    Hold, PhysicsError, Result,
    gas::Settled,
    near::{self, Around},
    solver::{Setup, whole},
    world::State,
};
use bytemuck::{Pod, Zeroable, bytes_of};
use gpu::{Buffer, Computation, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose};
use std::ops::Range;

const MATTER: &str = concat!(
    include_str!("shaders/matter.wgsl"),
    include_str!("shaders/near.wgsl"),
    include_str!("shaders/bodies.wgsl"),
    include_str!("shaders/shape.wgsl"),
);

/// Длина шага. То же число — `DT` в шейдере.
const DT: f32 = 1.0 / crate::STEPS_PER_SECOND as f32;
/// Крупинок в клетке в покое: `FULL`.
pub const GRAINS_IN_CELL: f32 = 4.0;
const GRAIN_BYTES: u64 = 64;
const GROUP: u32 = 64;
/// Так шейдер узнаёт, что тела или числа нет: `NOBODY` и `EMPTY`.
const NOBODY: u32 = u32::MAX;
/// Гуще этого вещество за мелкий шаг не считается: ответ бы раскачало.
const THICKEST: f32 = 0.45;

/// Где живёт вещество мира и сколько его может быть.
#[derive(Clone, Debug, PartialEq)]
pub struct Basin {
    /// Левый верхний угол сетки и сторона клетки, в единицах расчёта.
    pub corner: [f32; 2],
    pub cell: f32,
    /// Узлов в ряду и рядов.
    pub size: [u32; 2],
    /// Мелких шагов в шаге: сколько нужно, говорит [`Basin::shares_for`].
    pub shares: u32,
    /// Мест под крупинки.
    pub grains: usize,
    /// Чьё вещество: по клипу на каждое. По клипу решают, сквозь что оно проходит.
    pub clips: Vec<usize>,
}

essence::essence! {
    struct Basin { corner, cell, size, shares, grains, clips }
}

/// Вещество на одном шаге. Длины — в единицах расчёта, время — в секундах.
#[derive(Clone, Debug, PartialEq)]
pub struct Stuff {
    pub build: Build,
    /// Каких краёв кадра касается: низ, верх, лево, право.
    pub edges: [bool; 4],
    /// Во сколько раз тяжелее такого же куска обычного тела.
    pub weight: f32,
    /// Как быстро по нему идёт толчок: чем быстрее, тем меньше оно сжимается и тем больше мелких шагов ему нужно.
    pub sound: f32,
    /// Вязкость, квадратных единиц в секунду.
    pub thickness: f32,
    /// Трение о тела и края кадра.
    pub grip: f32,
    /// Сколько завихрений остаётся за секунду, от нуля до единицы.
    pub lively: f32,
    /// Насколько его слушается ветер.
    pub windage: f32,
    /// Какую долю скорости вдоль стенки оно теряет за секунду, просто касаясь её.
    pub sticky: f32,
    /// Крупинки, которые появляются на этом шаге. Пустой отрезок стоит там, где кончились прошлые.
    pub grains: Range<usize>,
    pub source: Source,
    /// Где источник в начале и в конце шага и во сколько раз он больше.
    pub stands: [Hold; 2],
    pub sizes: [f32; 2],
    /// Другое число — другой узор.
    pub seed: u32,
    /// Тело, внутрь которого вещество налито: оно держит его изнутри, как стакан.
    pub vessel: Option<usize>,
    /// Вещества больше нет: все его крупинки пропадают.
    pub is_gone: bool,
}

essence::essence! {
    struct Stuff {
        build, edges, weight, sound, thickness, grip, lively, windage, sticky, grains, source, stands,
        sizes, seed, vessel, is_gone,
    }
}

/// Чем вещество отвечает на сжатие и сдвиг. Сдвиг — в долях сопротивления сжатию.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Build {
    /// Держит только объём.
    Liquid,
    /// Возвращает форму.
    Springy { shear: f32 },
    /// Мнётся, если сдвинуть сильнее `hold`, и таким остаётся.
    Plastic { shear: f32, hold: f32 },
    /// Уминается: `crush` и `split` — сжатие и растяжение, после которых он уже не вернётся, `harden` — как он от этого крепнет.
    Snow {
        shear: f32,
        crush: f32,
        split: f32,
        harden: f32,
    },
    /// Сыплется и лежит откосом с таким углом, в радианах.
    Sand { shear: f32, slope: f32 },
}

essence::essence! {
    enum Build {
        Liquid,
        Springy { shear },
        Plastic { shear, hold },
        Snow { shear, crush, split, harden },
        Sand { shear, slope },
    }
}

/// Откуда берутся крупинки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// Струя: ширина и скорость.
    Spout { width: f32, speed: f32 },
    /// Прямоугольник с такими сторонами.
    Box { sides: [f32; 2], laid: Laid },
    /// Внутренность формы: угол и стороны прямоугольника вокруг неё.
    Form {
        form: usize,
        corner: [f32; 2],
        sides: [f32; 2],
        laid: Laid,
    },
}

essence::essence! {
    enum Source {
        Spout { width, speed },
        Box { sides, laid },
        Form { form, corner, sides, laid },
    }
}

/// Как крупинки ложатся внутри источника.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Laid {
    /// Рядами по столько штук: источник сразу полон.
    Rows(u32),
    /// Так же, но снизу вверх и понемногу. Ряды считают от крупинки `born`: каждое место занимают один раз.
    Rising { row: u32, born: usize },
    /// Наугад, не выше этой доли его высоты.
    Loose { level: f32 },
}

essence::essence! {
    enum Laid { Rows(row), Rising { row, born }, Loose { level } }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct StuffRecord {
    build: u32,
    clip: u32,
    edges: u32,
    origin: u32,
    first: u32,
    until: u32,
    form: u32,
    seed: u32,
    weight: f32,
    bulk: f32,
    shear: f32,
    thick: f32,
    crush: f32,
    split: f32,
    harden: f32,
    hold: f32,
    grip: f32,
    lively: f32,
    windage: f32,
    sticky: f32,
    from: [f32; 4],
    to: [f32; 4],
    spout: [f32; 2],
    half: [f32; 2],
    bounds: [[f32; 2]; 2],
    level: f32,
    row: u32,
    vessel: u32,
    is_gone: u32,
    born: u32,
    unused: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Order {
    step: u32,
    moments: u32,
    words: u32,
    bodies: u32,
    grains: u32,
    matters: u32,
    shares: u32,
    share: u32,
    told: u32,
    width: u32,
    height: u32,
    cell: f32,
    corner: [f32; 2],
}

impl Basin {
    /// Сколько мелких шагов нужно веществу, по которому толчок идёт со скоростью `sound`: за мелкий шаг ему нельзя уйти дальше
    /// соседнего узла.
    pub fn shares_for(cell: f32, sound: f32) -> u32 {
        /// Доля клетки за мелкий шаг. Больше — и вода взрывается.
        const REACH: f32 = 0.38;
        (sound * DT / (REACH * cell)).ceil().max(1.0) as u32
    }

    /// То же для густого: вязкость за мелкий шаг не должна разойтись дальше соседней клетки.
    pub fn shares_for_thickness(cell: f32, thickness: f32) -> u32 {
        let whole = GRAINS_IN_CELL * DT * thickness.max(0.0) / (cell * cell);
        (whole / THICKEST).ceil().max(1.0) as u32
    }

    /// Площадь одной крупинки, в квадратных единицах.
    pub fn grain_area(cell: f32) -> f32 {
        cell * cell / GRAINS_IN_CELL
    }

    fn nodes(&self) -> u32 {
        self.size[0] * self.size[1]
    }

    fn tiles(&self) -> u32 {
        near::tiles(self.size)
    }

    /// Проверяет, что записи шагов подходят этому миру.
    fn check(&self, stuffs: &[Stuff], (forms, bodies): (usize, usize)) -> Result<()> {
        let is_sound = stuffs.len() == self.clips.len()
            && stuffs.iter().all(|stuff| {
                let has_form = match stuff.source {
                    Source::Form { form, .. } => form < forms,
                    _ => true,
                };
                let has_vessel = stuff.vessel.is_none_or(|body| body < bodies);
                has_form && has_vessel && stuff.grains.end <= self.grains
            });
        if is_sound {
            Ok(())
        } else {
            Err(PhysicsError::Mismatch("веществу не досталось места".into()))
        }
    }

    pub(crate) fn record(&self, stuff: &Stuff, matter: usize) -> StuffRecord {
        let share = DT / self.shares as f32;
        // Внутри расчёта длины в клетках, а время в мелких шагах.
        let stiff = GRAINS_IN_CELL * (share / self.cell).powi(2);
        let whole = stuff.weight * stuff.sound * stuff.sound * stiff;
        let mut record = StuffRecord {
            clip: self.clips[matter] as u32,
            edges: (0..4)
                .map(|edge| u32::from(stuff.edges[edge]) << edge)
                .sum(),
            first: stuff.grains.start as u32,
            until: stuff.grains.end as u32,
            seed: stuff.seed,
            weight: stuff.weight,
            bulk: whole,
            thick: (GRAINS_IN_CELL * share * stuff.thickness / (self.cell * self.cell))
                .clamp(0.0, THICKEST)
                * stuff.weight,
            grip: stuff.grip.max(0.0),
            lively: stuff.lively.clamp(0.0, 1.0).powf(share),
            windage: stuff.windage.max(0.0),
            sticky: 1.0 - (1.0 - stuff.sticky.clamp(0.0, 1.0)).powf(share),
            level: 1.0,
            vessel: stuff.vessel.map_or(NOBODY, |body| body as u32),
            is_gone: u32::from(stuff.is_gone),
            born: NOBODY,
            ..StuffRecord::zeroed()
        };
        // Сдвиг берёт свою часть от общей упругости: скорость толчка от этого не растёт.
        let mut split = |shear: f32| {
            let shear = shear.clamp(0.01, 0.95);
            (record.bulk, record.shear) = (whole * (1.0 - shear), whole * shear * 0.5);
        };
        match stuff.build {
            Build::Liquid => record.build = 0,
            Build::Springy { shear } => {
                split(shear);
                record.build = 1;
            }
            Build::Plastic { shear, hold } => {
                split(shear);
                (record.build, record.hold) = (2, hold);
            }
            Build::Snow {
                shear,
                crush,
                split: tears,
                harden,
            } => {
                split(shear);
                (record.build, record.crush, record.split) = (3, crush, tears);
                record.harden = harden;
            }
            Build::Sand { shear, slope } => {
                split(shear);
                record.build = 4;
                let slope = slope.sin();
                // Конус Друкера — Прагера, вписанный в конус с таким углом откоса.
                record.hold = (2.0_f32 / 3.0).sqrt() * 2.0 * slope / (3.0 - slope);
            }
        }
        let [from, to] = [0, 1].map(|end| {
            let Hold { place, turn } = stuff.stands[end];
            [place[0], place[1], turn, stuff.sizes[end].max(0.01)]
        });
        (record.from, record.to) = (from, to);
        let laid = match stuff.source {
            Source::Spout { width, speed } => {
                record.spout = [width, speed];
                None
            }
            Source::Box { sides, laid } => {
                let half = sides.map(|side| side * 0.5);
                (record.origin, record.half) = (1, half);
                record.bounds = [half.map(|side| -side), sides];
                Some(laid)
            }
            Source::Form {
                form,
                corner,
                sides,
                laid,
            } => {
                (record.origin, record.form) = (2, form as u32);
                record.bounds = [corner, sides];
                Some(laid)
            }
        };
        match laid {
            Some(Laid::Rows(row)) => record.row = row.max(1),
            Some(Laid::Rising { row, born }) => {
                (record.row, record.born) = (row.max(1), born as u32);
            }
            Some(Laid::Loose { level }) => record.level = level.clamp(0.0, 1.0),
            None => {}
        }
        record
    }
}

/// Собранные проходы вещества.
pub(crate) struct Tools {
    around: ComputePipeline,
    pour: ComputePipeline,
    give: ComputePipeline,
    stir: ComputePipeline,
    take: ComputePipeline,
    heed: ComputePipeline,
    tell: ComputePipeline,
    report: ComputePipeline,
}

impl Tools {
    pub(crate) fn build(gpu: &Gpu) -> Result<Self> {
        let pipeline = |entry: &str| {
            gpu.create_compute_pipeline(&ComputeSpec {
                label: "matter.wgsl",
                wgsl: MATTER,
                entry,
            })
        };
        Ok(Self {
            around: pipeline("around")?,
            pour: pipeline("pour")?,
            give: pipeline("give")?,
            stir: pipeline("stir")?,
            take: pipeline("take")?,
            heed: pipeline("heed")?,
            tell: pipeline("tell")?,
            report: pipeline("report")?,
        })
    }
}

/// Вещество мира в видеопамяти.
pub(crate) struct Pool {
    basin: Basin,
    bodies: usize,
    before: Buffer,
    grains: Buffer,
    given: Buffer,
    flow: Buffer,
    near: Buffer,
    nudges: Buffer,
    swept: Buffer,
    heard: Buffer,
}

/// Записи вещества на отрезке шагов и куда оно рассказывает о себе.
pub(crate) struct Told<'a> {
    pub(crate) stuffs: &'a Buffer,
    pub(crate) tape: &'a Buffer,
    pub(crate) news: &'a Buffer,
}

/// Какой шаг считают.
#[derive(Clone, Copy)]
pub(crate) struct At {
    pub(crate) step: u32,
    pub(crate) told: u32,
    pub(crate) moments: u32,
    pub(crate) words: u32,
    /// Сколько крупинок уже появилось к концу шага.
    pub(crate) poured: usize,
}

impl Pool {
    /// `None` — вещества в мире нет.
    pub(crate) fn new(gpu: &Gpu, setup: &Setup<'_>) -> Result<Option<Self>> {
        let Some(basin) = &setup.basin else {
            return Ok(None);
        };
        let is_sound = basin.cell > 0.0
            && basin.shares > 0
            && basin.grains > 0
            && basin.size.iter().all(|side| *side > 8);
        if !is_sound {
            return Err(PhysicsError::Mismatch("веществу негде поместиться".into()));
        }
        let storage = |bytes: u64| gpu.create_storage(Purpose::Simulation, bytes);
        let bodies = setup.bodies.len() as u64;
        let nodes = u64::from(basin.nodes());
        Ok(Some(Self {
            before: storage(bodies * size_of::<State>() as u64)?,
            grains: storage(basin.grains as u64 * GRAIN_BYTES)?,
            given: storage(nodes * 12)?,
            flow: storage(nodes * 16)?,
            near: storage(near::bytes(basin.size))?,
            nudges: storage(bodies * 16)?,
            swept: storage(bodies * 16)?,
            heard: storage(16)?,
            basin: basin.clone(),
            bodies: setup.bodies.len(),
        }))
    }

    pub(crate) const fn basin(&self) -> &Basin {
        &self.basin
    }

    /// Сетка после только что пройденного шага. `None` — ни одной крупинки ещё нет, и в узлах может лежать что угодно.
    pub(crate) fn settled(&self, poured: usize) -> Option<Settled<'_>> {
        (poured > 0).then_some(Settled {
            basin: &self.basin,
            nodes: &self.flow,
        })
    }

    pub(crate) fn check(&self, stuffs: &[Stuff], forms: usize) -> Result<()> {
        self.basin.check(stuffs, (forms, self.bodies))
    }

    pub(crate) fn keep(&self, gpu: &Gpu, work: &mut Computation) -> Result<Buffer> {
        let kept = gpu.create_storage(Purpose::Simulation, self.grains.size())?;
        work.copy(whole(&self.grains), whole(&kept), self.grains.size())?;
        Ok(kept)
    }

    /// Возвращает крупинки к снимку. `None` — ни одной ещё нет.
    pub(crate) fn rewind(&self, work: &mut Computation, to: Option<&Buffer>) -> Result<()> {
        for scratch in [&self.given, &self.nudges, &self.heard] {
            work.clear(scratch);
        }
        match to {
            Some(kept) => work.copy(whole(kept), whole(&self.grains), kept.size())?,
            None => work.clear(&self.grains),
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
        told: &Told<'_>,
        at: At,
    ) -> Result<()> {
        let buffers = [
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
            told.stuffs,
            &self.grains,
            &self.given,
            &self.flow,
            &self.near,
            &self.nudges,
            &self.swept,
            told.tape,
            &self.heard,
            told.news,
        ];
        let Basin { size, shares, .. } = self.basin;
        let mut run = |pipeline: &ComputePipeline, share: u32, count: u32| {
            let order = Order {
                step: at.step,
                moments: at.moments,
                words: at.words,
                bodies: self.bodies as u32,
                grains: self.basin.grains as u32,
                matters: self.basin.clips.len() as u32,
                shares,
                share,
                told: at.told,
                width: size[0],
                height: size[1],
                cell: self.basin.cell,
                corner: self.basin.corner,
            };
            work.dispatch(&Dispatch {
                pipeline,
                textures: &[],
                buffers: &buffers,
                parameters: bytes_of(&order),
                groups: [count.div_ceil(GROUP).max(1), 1, 1],
            })
        };
        let poured = at.poured as u32;
        let bodies = self.bodies as u32;
        run(&tools.around, 0, self.basin.tiles())?;
        run(&tools.pour, 0, poured)?;
        for share in 0..shares {
            run(&tools.give, share, poured)?;
            run(&tools.stir, share, self.basin.nodes())?;
            run(&tools.take, share, poured)?;
            run(&tools.heed, share, bodies)?;
        }
        run(&tools.tell, 0, self.basin.grains as u32)?;
        run(&tools.report, 0, 1)?;
        Ok(())
    }

    /// Прошлые толчки тел новому шагу не нужны.
    pub(crate) fn forget(&self, work: &mut Computation) {
        work.clear(&self.swept);
    }
}
