//! Расчёт на видеокарте: буферы мира, конвейеры и отправка шагов.
use crate::{
    PhysicsError, Result,
    form::{Form, FormKind},
    gas::{self, Air, Haze},
    matter::{self, Basin, Pool, StuffRecord},
    near::Around,
    pond::{self, Pond, Waves},
    reel::{Reel, Snapshot},
    shatter::{At, Brittle, Remains, Reserve, Shards, Table, Tools},
    tie::{
        BondRecord, End, KnotRecord, MOST_OWN_TIES, Piece, PieceKind, PieceRecord, Tie, TieRecord,
    },
    world::{Body, MomentRecord, State, Step, StepRecord},
};
use bytemuck::{Pod, Zeroable, bytes_of, cast_slice};
use gpu::{
    Buffer, Computation, ComputePipeline, ComputeSpec, Dispatch, Download, Gpu, Purpose, Slice,
    Submission,
};
use std::{collections::HashMap, sync::Arc, time::Duration};

const SOLIDS: &str = concat!(
    include_str!("shaders/solids.wgsl"),
    include_str!("shaders/ties.wgsl"),
    include_str!("shaders/bodies.wgsl"),
    include_str!("shaders/shape.wgsl"),
);
const FIELD: &str = include_str!("shaders/form.wgsl");

/// Мелких шагов в шаге. То же число — `SHARES` в `solids.wgsl`.
const SHARES: u32 = 20;
/// Касания ищут раз в столько мелких шагов: `SEARCH_EVERY`.
const SEARCH_EVERY: u32 = 10;
/// Столько тел помещается в одну группу: `TOGETHER`.
const TOGETHER: usize = 256;
/// Столько тел берёт группа отдельного прохода.
const GROUP: u32 = 64;
/// Слов на тело в списках соседей и касаний: `LINKS`.
const LINK_WORDS: u64 = 165;
/// Своих касаний у тела: `OWN`, и байтов на каждое.
const OWN: u64 = 14;
const CONTACT_BYTES: u64 = 56;
const DRAFT_BYTES: u64 = 64;
const PULL_BYTES: u64 = 48;
const LEAD_BYTES: u64 = 32;

/// Ударов за шаг процессору рассказывают не больше стольких: `EARS`.
const EARS: usize = 64;
/// Записей на шаг в рассказе: удары и заголовок.
const NEWS: usize = EARS + 1;

/// Сколько ждать одну отправку, прежде чем назвать это отказом карты. Сам расчёт порции короче в тысячи раз, а долгой бывает первая: программный рисовальщик (lavapipe)
/// собирает шейдеры прямо в отправке — на свободном ядре две секунды, на занятой слабой машине больше десяти, и готовое падение объявлялось сорвавшимся. Ждёт этого
/// свой поток расчёта, а зависшую карту раньше называет сама система. Столько же ждут и другую фоновую работу видеокарты (плавные кадры, лица, модели).
pub(crate) const PATIENCE: Duration = Duration::from_secs(60);

/// Из чего собран мир. Всё, кроме форм и тел, можно оставить пустым.
#[derive(Clone, Debug, Default)]
pub struct Setup<'a> {
    pub forms: &'a [Form],
    /// Сначала твёрдые тела, потом узелки — кусками подряд.
    pub bodies: &'a [Body],
    /// Пары клипов, которые проходят друг сквозь друга.
    pub strangers: &'a [(usize, usize)],
    pub ties: &'a [Tie],
    pub pieces: &'a [Piece],
    /// Кто бьётся и какие тела станут его осколками.
    pub brittle: &'a [Brittle],
    /// Сетка вещества. `None` — его в мире нет.
    pub basin: Option<Basin>,
    /// Сетка дыма и огня. `None` — их в мире нет.
    pub air: Option<Air>,
    /// Сетка кругов на воде. `None` — их в мире нет.
    pub pond: Option<Pond>,
}

/// Собранный мир: формы и тела уже в видеопамяти.
pub struct Solver {
    gpu: Gpu,
    pipelines: Arc<Pipelines>,
    world: World,
    bodies: usize,
    forms: usize,
    /// Слов в строке таблицы «кто с кем не сталкивается».
    words: u32,
    /// Сколько каких записей должно быть в шаге.
    moments: usize,
    bonds: usize,
    anchors: usize,
    pieces: usize,
    shards: Shards,
    pool: Option<Pool>,
    haze: Option<Haze>,
    waves: Option<Waves>,
    /// С чего начать, прежде чем идти дальше. `None` — с того, на чём остановились.
    start: Option<Start>,
}

enum Start {
    /// Тел ещё не отпускали.
    Nothing,
    From(Snapshot),
}

/// Собранные шейдеры. Они одни на все миры: собирать их заново на каждый мир дольше, чем считать его.
#[derive(Clone)]
pub struct Programs {
    gpu: Gpu,
    pipelines: Arc<Pipelines>,
}

impl Programs {
    pub fn build(gpu: &Gpu) -> Result<Self> {
        Ok(Self {
            gpu: gpu.clone(),
            pipelines: Arc::new(Pipelines::build(gpu)?),
        })
    }
}

struct Pipelines {
    together: ComputePipeline,
    passes: [ComputePipeline; 18],
    tools: Tools,
    matter: matter::Tools,
    gas: gas::Tools,
    pond: pond::Tools,
}

/// Буферы, которые не меняются от шага к шагу или живут только внутри расчёта.
struct World {
    forms: Buffer,
    points: Buffer,
    fields: Buffer,
    bodies: Buffer,
    strangers: Buffer,
    states: Buffer,
    drafts: Buffer,
    links: Buffer,
    contacts: Buffer,
    ties: Buffer,
    fastened: Buffer,
    pieces: Buffer,
    pulls: Buffer,
    leads: Buffer,
    ears: Buffer,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BodyRecord {
    light: f32,
    nimble: f32,
    form: u32,
    clip: u32,
    moment: u32,
    kind: u32,
    piece: u32,
    fan: u32,
    spot: [f32; 2],
    puff: [f32; 2],
    around: [u32; 4],
    first_tie: u32,
    ties: u32,
    unused: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FieldOrder {
    corner: [f32; 2],
    cell: f32,
    width: u32,
    height: u32,
    start: u32,
    segments: u32,
    count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Order {
    first: u32,
    steps: u32,
    bodies: u32,
    words: u32,
    told: u32,
    pass_step: u32,
    pass_share: u32,
    moments: u32,
    bonds: u32,
    pieces: u32,
}

/// Отправленные шаги. Процессору от них достаются только удары.
pub struct Batch {
    news: Download,
    /// Что рассказало вещество: скорость и сколько раз число не поместилось.
    matter: Option<Download>,
    submission: Submission,
}

/// Что процессор узнаёт о шаге, сколько бы в мире ни было тел.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct News {
    /// Скорость самого быстрого тела, единиц в секунду.
    pub fastest: f32,
    /// Самое быстрое вращение, радианов в секунду. У узелка — как быстро он идёт на зрителя.
    pub spin: f32,
    /// Скорость самой быстрой точки края: мелкий осколок вертится быстро, но далеко его края не уходят.
    pub swiftest: f32,
    /// Скорость самой быстрой крупинки вещества.
    pub flowing: f32,
    /// Сколько раз веществу не хватило чисел: его сжали сильнее, чем оно умеет считать.
    pub overflows: u32,
    /// Самые сильные удары.
    pub hits: Vec<Knock>,
}

/// Удар тела обо что-нибудь.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knock {
    pub body: usize,
    /// Скорость сближения, единиц в секунду.
    pub speed: f32,
    pub place: [f32; 2],
}

impl Solver {
    pub fn new(programs: &Programs, setup: &Setup<'_>) -> Result<Self> {
        // Миру из одного вещества, дыма или волн тела не нужны, а расчёту нужна хоть одна запись: ею станет тело, которого нет на месте.
        let nobody = (vec![Form::knot(1.0, 1.0)], [Body::solid(0, 0, 0)]);
        let has_flow = setup.basin.is_some() || setup.air.is_some() || setup.pond.is_some();
        let is_empty = setup.bodies.is_empty() && has_flow;
        let setup = &Setup {
            forms: if is_empty && setup.forms.is_empty() {
                &nobody.0
            } else {
                setup.forms
            },
            bodies: if is_empty { &nobody.1 } else { setup.bodies },
            ..setup.clone()
        };
        let gpu = &programs.gpu;
        let Setup { forms, bodies, .. } = *setup;
        if bodies.iter().any(|body| body.form >= forms.len()) || bodies.is_empty() {
            return Err(mismatch("телу не досталось формы"));
        }
        let fasteners = Fasteners::of(setup)?;
        let count = bodies.len() as u64;
        let storage = |bytes: u64| gpu.create_storage(Purpose::Simulation, bytes);
        let pieces: Vec<PieceRecord> = setup.pieces.iter().map(PieceRecord::new).collect();
        let (table, words) = strangers(setup);
        let reserve = Reserve::of(setup)?;
        let shapes = Shapes::of(forms.iter().chain(&reserve.forms));
        // Резка меняет формы и тела прямо на карте.
        let is_changed = !setup.brittle.is_empty();
        let table_of = |bytes: &[u8]| -> Result<Buffer> {
            if !is_changed {
                return Ok(gpu.create_geometry(&[bytes])?);
            }
            let buffer = storage(bytes.len() as u64)?;
            let mut work = gpu.computation()?;
            work.write(whole(&buffer), bytes)?;
            work.submit()?;
            Ok(buffer)
        };
        let records = fasteners.bodies(setup, &reserve);
        let world = World {
            forms: table_of(cast_slice(&shapes.records))?,
            points: table_of(cast_slice(&shapes.points))?,
            fields: shapes.fields(gpu)?,
            bodies: table_of(cast_slice(&records))?,
            strangers: gpu.create_geometry(&[cast_slice(&table)])?,
            states: storage(count * size_of::<State>() as u64)?,
            drafts: storage(count * DRAFT_BYTES)?,
            links: storage(count * LINK_WORDS * 4)?,
            contacts: storage(count * OWN * CONTACT_BYTES)?,
            ties: gpu.create_geometry(&[some(&fasteners.ties, &TieRecord::zeroed())])?,
            fastened: gpu.create_geometry(&[some(&fasteners.fastened, &0_u32)])?,
            pieces: gpu.create_geometry(&[some(&pieces, &PieceRecord::NONE)])?,
            pulls: storage(setup.ties.len().max(1) as u64 * PULL_BYTES)?,
            leads: storage(setup.pieces.len().max(1) as u64 * LEAD_BYTES)?,
            // Кроме ударов — самая большая скорость, самое быстрое вращение и самая быстрая точка края.
            ears: storage((EARS as u64 + 3) * 4)?,
        };
        Ok(Self {
            gpu: gpu.clone(),
            pipelines: programs.pipelines.clone(),
            world,
            bodies: bodies.len(),
            forms: forms.len(),
            words,
            // Общая для всех шагов запись «тела нет»: приносить её не нужно.
            moments: if is_empty {
                0
            } else {
                bodies.iter().map(|body| body.moment + 1).max().unwrap_or(1)
            },
            bonds: fasteners.bonds,
            anchors: fasteners.anchors,
            pieces: setup.pieces.len(),
            shards: Shards::new(gpu, &reserve)?,
            pool: Pool::new(gpu, setup)?,
            haze: Haze::new(gpu, setup)?,
            waves: Waves::new(gpu, setup)?,
            start: Some(Start::Nothing),
        })
    }

    /// Следующие шаги пойдут от этого состояния. `None` — с самого начала.
    pub fn rewind(&mut self, to: Option<Snapshot>) {
        self.start = Some(to.map_or(Start::Nothing, Start::From));
    }

    /// Запоминает состояние, на котором расчёт стоит сейчас. Копия делается на карте.
    pub fn keep(&mut self) -> Result<Snapshot> {
        let bytes = (self.bodies * size_of::<State>()) as u64;
        let kept = self.gpu.create_storage(Purpose::Simulation, bytes)?;
        let mut work = self.gpu.computation()?;
        self.stand_at_start(&mut work)?;
        work.copy(whole(&self.world.states), whole(&kept), bytes)?;
        let broken = self.shards.keep(&self.gpu, &mut work)?;
        let grains = self.pool.as_ref();
        let grains = grains.map(|pool| pool.keep(&self.gpu, &mut work));
        let grains = grains.transpose()?;
        let haze = self.haze.as_ref();
        let gas = haze.map(|haze| haze.keep(&self.gpu, &mut work));
        let gas = gas.transpose()?;
        let waves = self.waves.as_ref();
        let waves = waves.map(|waves| waves.keep(&self.gpu, &mut work));
        let waves = waves.transpose()?;
        work.submit()?;
        Ok(Snapshot {
            states: kept,
            broken,
            grains,
            gas,
            waves,
        })
    }

    fn stand_at_start(&mut self, work: &mut Computation) -> Result<()> {
        let Some(start) = self.start.take() else {
            return Ok(());
        };
        let world = &self.world;
        work.clear(&world.ears);
        match start {
            Start::Nothing => {
                work.clear(&world.states);
                self.shards.rewind(work, None)?;
                if let Some(pool) = &self.pool {
                    pool.rewind(work, None)?;
                }
                if let Some(haze) = &self.haze {
                    haze.rewind(work, None)?;
                }
                if let Some(waves) = &self.waves {
                    waves.rewind(work, None)?;
                }
            }
            Start::From(Snapshot {
                states,
                broken,
                grains,
                gas,
                waves: water,
            }) => {
                let bytes = (self.bodies * size_of::<State>()) as u64;
                work.copy(whole(&states), whole(&world.states), bytes)?;
                self.shards.rewind(work, broken.as_ref())?;
                if let Some(pool) = &self.pool {
                    pool.rewind(work, grains.as_ref())?;
                }
                if let Some(haze) = &self.haze {
                    haze.rewind(work, gas.as_ref())?;
                }
                if let Some(waves) = &self.waves {
                    waves.rewind(work, water.as_ref())?;
                }
            }
        }
        // Записей шага и ленты возвращённому узору не нужно: на их месте то, что есть под рукой.
        let table = self.table(&world.strangers, &world.drafts);
        self.shards.rebuild(work, &self.pipelines.tools, &table)
    }

    const fn table<'a>(&'a self, moments: &'a Buffer, told: &'a Buffer) -> Table<'a> {
        let world = &self.world;
        Table {
            forms: &world.forms,
            points: &world.points,
            fields: &world.fields,
            bodies: &world.bodies,
            moments,
            states: &world.states,
            told,
        }
    }

    /// Проходит шаги и пишет места тел на ленту, начиная с её записи `first`.
    pub fn run(&mut self, steps: &[Step], reel: &Reel, first: usize) -> Result<Batch> {
        if steps.is_empty() || reel.bodies != self.bodies || first + steps.len() > reel.steps {
            return Err(mismatch("шагам не хватило ленты"));
        }
        if steps.iter().any(|step| {
            step.moments.len() != self.moments
                || step.bonds.len() != self.bonds
                || step.anchors.len() != self.anchors
        }) {
            return Err(mismatch("в шаге не столько записей, сколько нужно миру"));
        }
        let mut living = steps
            .iter()
            .flat_map(|step| &step.moments)
            .filter_map(|moment| moment.living);
        if living.any(|living| living.between.iter().any(|form| *form >= self.forms)) {
            return Err(mismatch("силуэту не досталось формы"));
        }
        let flow = self.flow(steps, reel)?;
        let smoke = self.smoke(steps, reel)?;
        let swell = self.swell(steps, reel)?;
        let weather: Vec<StepRecord> = steps.iter().map(Step::record).collect();
        let moments = steps.iter().flat_map(|step| &step.moments);
        let moments: Vec<MomentRecord> = moments.map(crate::world::Moment::record).collect();
        let weather = self.gpu.create_geometry(&[cast_slice(&weather)])?;
        let absent = crate::Moment::ABSENT.record();
        let moments = self.gpu.create_geometry(&[some(&moments, &absent)])?;
        let bonds = steps.iter().flat_map(|step| &step.bonds);
        let bonds: Vec<BondRecord> = bonds.map(crate::tie::Bond::record).collect();
        let bonds = self
            .gpu
            .create_geometry(&[some(&bonds, &BondRecord::zeroed())])?;
        let anchors = steps.iter().flat_map(|step| &step.anchors);
        let anchors: Vec<[[f32; 2]; 2]> = anchors.copied().collect();
        let anchors = self
            .gpu
            .create_geometry(&[some(&anchors, &[[0.0; 2]; 2])])?;
        let bytes = (steps.len() * NEWS * size_of::<[f32; 4]>()) as u64;
        let news = self.gpu.create_storage(Purpose::Simulation, bytes)?;
        let mut work = self.gpu.computation()?;
        self.stand_at_start(&mut work)?;
        let buffers = [
            &self.world.forms,
            &self.world.points,
            &self.world.fields,
            &self.world.bodies,
            &weather,
            &moments,
            &self.world.strangers,
            &self.world.states,
            &self.world.drafts,
            &self.world.links,
            &self.world.contacts,
            &reel.records,
            &self.world.ties,
            &self.world.fastened,
            &self.world.pieces,
            &bonds,
            &anchors,
            &self.world.pulls,
            &self.world.leads,
            &news,
            &self.world.ears,
            &self.shards.fates,
            &self.shards.cells,
        ];
        let table = self.table(&moments, &reel.records);
        let fragile = steps.iter().flat_map(|step| &step.moments);
        let mut fragile = fragile.filter_map(|moment| moment.fragile);
        let remains = if fragile.any(|own| own.breaks_off < 1.0) {
            Remains::Something
        } else {
            Remains::Nothing
        };
        for step in 0..steps.len() as u32 {
            let told = first as u32 + step;
            self.shards.before(&mut work, &self.world.states)?;
            if let Some(pool) = &self.pool {
                pool.before(&mut work, &self.world.states)?;
            }
            if let Some(haze) = &self.haze {
                haze.before(&mut work, &self.world.states)?;
            }
            if let Some(waves) = &self.waves {
                waves.before(&mut work, &self.world.states)?;
            }
            self.record(&mut work, &buffers, (step, told))?;
            let at = At {
                step,
                told,
                moments: self.moments as u32,
            };
            let tools = &self.pipelines.tools;
            self.shards.after(&mut work, tools, &table, (at, remains))?;
            let around = Around {
                forms: &self.world.forms,
                fields: &self.world.fields,
                cells: &self.shards.cells,
                bodies: &self.world.bodies,
                steps: &weather,
                moments: &moments,
                strangers: &self.world.strangers,
                fates: &self.shards.fates,
                states: &self.world.states,
            };
            if let (Some(pool), Some(flow)) = (&self.pool, &flow) {
                let own = matter::Told {
                    stuffs: &flow.stuffs,
                    tape: flow.tape,
                    news: &flow.news,
                };
                let at = matter::At {
                    step,
                    told,
                    moments: self.moments as u32,
                    words: self.words,
                    poured: flow.poured[step as usize],
                };
                pool.forget(&mut work);
                pool.after(&mut work, &self.pipelines.matter, &around, &own, at)?;
            }
            if let (Some(haze), Some((records, tape))) = (&self.haze, &smoke) {
                let at = gas::At {
                    step,
                    told,
                    moments: self.moments as u32,
                    words: self.words,
                    age: steps[step as usize].age,
                };
                let tools = &self.pipelines.gas;
                let matter = self.pool.as_ref().zip(flow.as_ref());
                let matter =
                    matter.and_then(|(pool, flow)| pool.settled(flow.poured[step as usize]));
                haze.after(&mut work, tools, &around, (records, tape), matter, at)?;
            }
            if let (Some(waves), Some((records, tape))) = (&self.waves, &swell) {
                let own = &steps[step as usize];
                let at = gas::At {
                    step,
                    told,
                    moments: self.moments as u32,
                    words: self.words,
                    age: own.age,
                };
                let sways = waves.pond().sways(own);
                let tools = &self.pipelines.pond;
                waves.after(&mut work, tools, &around, (records, tape), (at, sways))?;
            }
        }
        if let Some(cells) = &reel.cells {
            work.copy(whole(&self.shards.cells), whole(cells), cells.size())?;
        }
        let news = work.download(whole(&news), bytes)?;
        let told = flow.map(|flow| work.download(whole(&flow.news), flow.news.size()));
        Ok(Batch {
            news,
            matter: told.transpose()?,
            submission: work.submit()?,
        })
    }

    /// Записи вещества на эти шаги. `None` — его в мире нет.
    fn flow<'a>(&self, steps: &[Step], reel: &'a Reel) -> Result<Option<Flow<'a>>> {
        let Some(pool) = &self.pool else {
            let is_empty = steps.iter().all(|step| step.stuffs.is_empty());
            return is_empty
                .then_some(None)
                .ok_or_else(|| mismatch("веществу негде поместиться"));
        };
        let basin = pool.basin();
        let tape = reel.grains.as_ref();
        let Some((tape, _)) = tape.filter(|(_, count)| *count == basin.grains) else {
            return Err(mismatch("веществу не хватило ленты"));
        };
        let mut records: Vec<StuffRecord> = Vec::new();
        for step in steps {
            pool.check(&step.stuffs, self.forms)?;

            let stuffs = step.stuffs.iter().enumerate();
            records.extend(stuffs.map(|(number, stuff)| basin.record(stuff, number)));
        }
        let poured = steps.iter().map(|step| {
            let ends = step.stuffs.iter().map(|stuff| stuff.grains.end);
            ends.max().unwrap_or(0)
        });
        let bytes = (steps.len() * size_of::<[f32; 4]>()) as u64;
        Ok(Some(Flow {
            stuffs: self.gpu.create_geometry(&[cast_slice(&records)])?,
            news: self.gpu.create_storage(Purpose::Simulation, bytes)?,
            poured: poured.collect(),
            tape,
        }))
    }

    /// Записи дыма на эти шаги и лента для него. `None` — его в мире нет.
    fn smoke<'a>(&self, steps: &[Step], reel: &'a Reel) -> Result<Option<(Buffer, &'a Buffer)>> {
        let Some(haze) = &self.haze else {
            let is_empty = steps.iter().all(|step| step.gases.is_empty());
            return is_empty
                .then_some(None)
                .ok_or_else(|| mismatch("дыму негде поместиться"));
        };
        let air = haze.air();
        let tape = reel.gas.as_ref();
        let Some((tape, _)) = tape.filter(|(_, words)| *words == air.words()) else {
            return Err(mismatch("дыму не хватило ленты"));
        };
        let records = air.records(steps, (self.forms, self.bodies))?;
        Ok(Some((self.gpu.create_geometry(&[&records])?, tape)))
    }

    /// Записи кругов на воде на эти шаги и лента для них. `None` — их в мире нет.
    fn swell<'a>(&self, steps: &[Step], reel: &'a Reel) -> Result<Option<(Buffer, &'a Buffer)>> {
        let Some(waves) = &self.waves else {
            let is_empty = steps.iter().all(|step| step.ripples.is_empty());
            return is_empty
                .then_some(None)
                .ok_or_else(|| mismatch("волнам негде поместиться"));
        };
        let pond = waves.pond();
        let tape = reel.waves.as_ref();
        let Some((tape, _)) = tape.filter(|(_, words)| *words == pond.words()) else {
            return Err(mismatch("волнам не хватило ленты"));
        };
        let records = pond.records(steps)?;
        Ok(Some((self.gpu.create_geometry(&[&records])?, tape)))
    }

    /// Записывает один шаг: одним запуском, пока все тела помещаются в группу, иначе проход за проходом. Считают
    /// оба пути одними и теми же функциями.
    /// `told` — которой записью ленты станет шаг.
    fn record(
        &self,
        work: &mut Computation,
        buffers: &[&Buffer],
        (step, told): (u32, u32),
    ) -> Result<()> {
        let order = |share: u32| Order {
            first: step,
            steps: 1,
            bodies: self.bodies as u32,
            words: self.words,
            told,
            pass_step: step,
            pass_share: share,
            moments: self.moments as u32,
            bonds: self.bonds as u32,
            pieces: self.pieces as u32,
        };
        if self.bodies <= TOGETHER {
            return Ok(work.dispatch(&Dispatch {
                pipeline: &self.pipelines.together,
                textures: &[],
                buffers,
                parameters: bytes_of(&order(0)),
                groups: [1, 1, 1],
            })?);
        }
        let groups = (self.bodies as u32).div_ceil(GROUP);
        let mut pass = |pass: Pass, share: u32| {
            work.dispatch(&Dispatch {
                pipeline: &self.pipelines.passes[pass as usize],
                textures: &[],
                buffers,
                parameters: bytes_of(&order(share)),
                groups: [groups, 1, 1],
            })
        };
        pass(Pass::Begin, 0)?;
        pass(Pass::Enter, 0)?;
        pass(Pass::Sink, 0)?;
        for share in 0..SHARES {
            if share % SEARCH_EVERY == 0 {
                pass(Pass::Touch, share)?;
                pass(Pass::Gather, share)?;
            }
            pass(Pass::Move, share)?;
            if self.pieces + self.bonds > 0 {
                for next in [
                    Pass::Lead,
                    Pass::Tie,
                    Pass::Tied,
                    Pass::Chain,
                    Pass::Chained,
                ] {
                    pass(next, share)?;
                }
            }
            for next in [
                Pass::Press,
                Pass::Weigh,
                Pass::Shift,
                Pass::Bounce,
                Pass::Settle,
            ] {
                pass(next, share)?;
            }
        }
        pass(Pass::Finish, 0)?;
        pass(Pass::Tell, 0)?;
        Ok(())
    }
}

/// Вещество на отрезке шагов.
struct Flow<'a> {
    stuffs: Buffer,
    news: Buffer,
    /// Сколько крупинок появилось к концу каждого шага.
    poured: Vec<usize>,
    tape: &'a Buffer,
}

/// Проходы шага, когда тел много. Порядок тот же, что в `Pipelines::PASSES`.
#[derive(Clone, Copy)]
enum Pass {
    Begin,
    Enter,
    Sink,
    Touch,
    Gather,
    Move,
    Press,
    Weigh,
    Shift,
    Bounce,
    Settle,
    Finish,
    Lead,
    Tie,
    Tied,
    Chain,
    Chained,
    Tell,
}

impl Pipelines {
    const PASSES: [&str; 18] = [
        "pass_begin",
        "pass_enter",
        "pass_sink",
        "pass_touch",
        "pass_gather",
        "pass_move",
        "pass_press",
        "pass_weigh",
        "pass_shift",
        "pass_bounce",
        "pass_settle",
        "pass_finish",
        "pass_lead",
        "pass_tie",
        "pass_tied",
        "pass_chain",
        "pass_chained",
        "pass_tell",
    ];

    fn build(gpu: &Gpu) -> Result<Self> {
        let pipeline = |entry: &str| {
            gpu.create_compute_pipeline(&ComputeSpec {
                label: "solids.wgsl",
                wgsl: SOLIDS,
                entry,
            })
        };
        let passes: Vec<_> = Self::PASSES
            .iter()
            .map(|entry| pipeline(entry))
            .collect::<std::result::Result<_, _>>()?;
        Ok(Self {
            together: pipeline("together")?,
            tools: Tools::build(gpu)?,
            matter: matter::Tools::build(gpu)?,
            gas: gas::Tools::build(gpu)?,
            pond: pond::Tools::build(gpu)?,
            passes: passes
                .try_into()
                .map_err(|_| mismatch("проходов не столько, сколько имён"))?,
        })
    }
}

/// Пустых буферов не бывает, а связи нужны не всякому миру.
fn some<'a, T: Pod>(records: &'a [T], empty: &'a T) -> &'a [u8] {
    if records.is_empty() {
        bytes_of(empty)
    } else {
        cast_slice(records)
    }
}

/// Таблица «кто с кем не сталкивается» и сколько в её строке слов.
fn strangers(setup: &Setup<'_>) -> (Vec<u32>, u32) {
    let clips = setup.bodies.iter().map(|body| body.clip);
    let pools = setup.basin.iter().flat_map(|basin| &basin.clips);
    let smokes = setup.air.iter().flat_map(|air| &air.clips);
    let waters = setup.pond.iter().flat_map(|pond| &pond.clips);
    let clips = clips
        .chain(pools.chain(smokes).chain(waters).copied())
        .max()
        .map_or(1, |clip| clip + 1);
    let words = clips.div_ceil(32);
    let mut table = vec![0_u32; words * clips];
    for (one, other) in setup.strangers {
        for (row, column) in [(one, other), (other, one)] {
            if *row < clips && *column < clips {
                table[row * words + column / 32] |= 1 << (column % 32);
            }
        }
    }
    (table, words as u32)
}

/// Связи, разложенные по телам: каждое должно быстро найти свои.
struct Fasteners {
    ties: Vec<TieRecord>,
    /// Номера связей подряд у каждого тела; младший бит — тело на другом конце.
    fastened: Vec<u32>,
    /// Сколько связей у каждого тела.
    counts: Vec<u32>,
    /// Сколько связей делят тело: обычных и верёвок.
    fans: Vec<[u32; 2]>,
    bonds: usize,
    anchors: usize,
}

impl Fasteners {
    fn of(setup: &Setup<'_>) -> Result<Self> {
        let bodies = setup.bodies.len();
        let mut chained = vec![false; setup.ties.len()];
        let mut knots = setup
            .bodies
            .iter()
            .filter(|body| body.knot.is_some())
            .count();
        for piece in setup.pieces {
            if piece.knots.end > bodies || piece.knots.is_empty() {
                return Err(mismatch("куску не досталось узелков"));
            }
            knots = knots.saturating_sub(piece.knots.len());
            if let PieceKind::Cord { ties } = &piece.kind {
                let links = setup.ties.get(ties.clone());
                let Some(links) = links else {
                    return Err(mismatch("верёвке не досталось звеньев"));
                };
                // Первое звено может держать верёвку за картинку или за предмет: тогда оно принадлежит тому же узелку, что и второе.
                let is_start = |pair: &[Tie]| pair[0].body == pair[1].body;
                let is_next = |pair: &[Tie]| matches!(pair[0].other, End::Body { body, .. } if body == pair[1].body);
                let mut pairs = links.windows(2).enumerate();
                let is_whole =
                    pairs.all(|(place, pair)| is_next(pair) || (place == 0 && is_start(pair)));
                if !is_whole {
                    return Err(mismatch("звенья верёвки идут не подряд"));
                }
                chained[ties.clone()].fill(true);
            }
        }
        if knots > 0 {
            return Err(mismatch("узелок не принадлежит ни одному куску"));
        }
        let mut own: Vec<Vec<u32>> = vec![Vec::new(); bodies];
        let mut places = vec![0_u32; bodies];
        let mut fans = vec![[0_u32; 2]; bodies];
        let mut records = Vec::with_capacity(setup.ties.len());
        let (mut bonds, mut anchors) = (0, 0);
        for (number, tie) in setup.ties.iter().enumerate() {
            let other = match tie.other {
                End::Body { body, .. } => Some(body),
                End::Anchor(anchor) => {
                    anchors = anchors.max(anchor + 1);
                    None
                }
            };
            if tie.body >= bodies || other.is_some_and(|other| other >= bodies) {
                return Err(mismatch("связь держится за тело, которого нет"));
            }
            if places[tie.body] as usize >= MOST_OWN_TIES {
                return Err(mismatch("у тела слишком много своих связей"));
            }
            bonds = bonds.max(tie.bond + 1);
            records.push(TieRecord::new(tie, chained[number], places[tie.body]));
            places[tie.body] += 1;
            own[tie.body].push((number as u32) << 1);
            // Звенья одной верёвки делят узелок сами, когда решаются вместе: тело между верёвками делят концы.
            let is_knot = |body: usize| setup.bodies[body].knot.is_some();
            let fan = usize::from(chained[number]);
            if !(chained[number] && is_knot(tie.body)) {
                fans[tie.body][fan] += 1;
            }
            if let Some(other) = other {
                own[other].push((number as u32) << 1 | 1);
                if !(chained[number] && is_knot(other)) {
                    fans[other][fan] += 1;
                }
            }
        }
        bridge(setup.ties, &chained, &mut records);
        for piece in setup.pieces {
            if let PieceKind::Jelly { bond } = piece.kind {
                bonds = bonds.max(bond + 1);
            }
        }
        Ok(Self {
            ties: records,
            counts: own.iter().map(|own| own.len() as u32).collect(),
            fastened: own.concat(),
            fans,
            bonds,
            anchors,
        })
    }

    fn bodies(&self, setup: &Setup<'_>, reserve: &Reserve) -> Vec<BodyRecord> {
        let mut first_tie = 0;
        let bodies = setup.bodies.iter().enumerate();
        bodies
            .map(|(number, body)| {
                let form = &setup.forms[body.form];
                let knot = KnotRecord::new(body.knot.as_ref());
                let piece = setup
                    .pieces
                    .iter()
                    .position(|piece| piece.knots.contains(&number));
                let [ties, chains] = self.fans[number];
                let form_number = reserve.form_of[number].unwrap_or(body.form as u32);
                let (brittle, role) = reserve.roles[number].unwrap_or_default();
                let record = BodyRecord {
                    light: 1.0 / form.area,
                    nimble: 1.0 / form.inertia,
                    form: form_number,
                    clip: body.clip as u32,
                    moment: body.moment as u32,
                    kind: knot.kind | role,
                    piece: piece.map_or(brittle, |piece| piece as u32),
                    fan: ties | chains << 16,
                    spot: knot.spot,
                    puff: knot.puff,
                    around: knot.around,
                    first_tie,
                    ties: self.counts[number],
                    unused: [0; 2],
                };
                first_tie += self.counts[number];
                record
            })
            .collect()
    }
}

/// Формы мира подряд, как их читает шейдер.
struct Shapes {
    records: Vec<crate::form::FormRecord>,
    points: Vec<[f32; 2]>,
    segments: Vec<[f32; 4]>,
    fields: Vec<FieldOrder>,
    cells: u32,
}

impl Shapes {
    fn of<'a>(forms: impl Iterator<Item = &'a Form>) -> Self {
        let mut shapes = Self {
            records: Vec::new(),
            points: Vec::new(),
            segments: Vec::new(),
            fields: Vec::new(),
            cells: 0,
        };
        for form in forms {
            let first_point = shapes.points.len() as u32;
            shapes.records.push(form.record(first_point, shapes.cells));
            shapes.points.extend(&form.points);
            let FormKind::Field(grid) = form.kind else {
                continue;
            };
            shapes.fields.push(FieldOrder {
                corner: grid.corner,
                cell: grid.cell,
                width: grid.size[0],
                height: grid.size[1],
                start: shapes.cells,
                segments: shapes.segments.len() as u32,
                count: form.segments.len() as u32,
            });
            shapes.segments.extend(&form.segments);
            shapes.cells += grid.cells();
        }
        shapes
    }

    /// Считает поля расстояний. Делается один раз на мир.
    fn fields(&self, gpu: &Gpu) -> Result<Buffer> {
        // Пустых буферов не бывает, а поле нужно не всякому миру.
        let bytes = u64::from(self.cells.max(1)) * 4;
        let fields = gpu.create_storage(Purpose::Simulation, bytes)?;
        if self.fields.is_empty() {
            return Ok(fields);
        }
        let segments = gpu.create_geometry(&[cast_slice(&self.segments)])?;
        let pipeline = gpu.create_compute_pipeline(&ComputeSpec {
            label: "form.wgsl",
            wgsl: FIELD,
            entry: "main",
        })?;
        // У силуэта форм бывают тысячи, а одну отправку видеокарта должна закончить за доли секунды.
        const AT_ONCE: usize = 64;
        for some in self.fields.chunks(AT_ONCE) {
            let mut work = gpu.computation()?;
            for field in some {
                work.dispatch(&Dispatch {
                    pipeline: &pipeline,
                    textures: &[],
                    buffers: &[&segments, &fields],
                    parameters: bytes_of(field),
                    groups: [field.width.div_ceil(8), field.height.div_ceil(8), 1],
                })?;
            }
            work.submit()?;
        }
        Ok(fields)
    }
}

impl Batch {
    /// Ждёт видеокарту. После этого лента готова, а здесь — удары каждого шага.
    pub fn wait(&self, gpu: &Gpu) -> Result<Vec<News>> {
        let bytes = self.news.read(gpu, self.submission, PATIENCE)?;
        let records: Vec<[f32; 4]> = bytemuck::allocation::pod_collect_to_vec(bytes);
        let matter: Vec<[f32; 4]> = match &self.matter {
            Some(told) => {
                let bytes = told.read(gpu, self.submission, PATIENCE)?;
                bytemuck::allocation::pod_collect_to_vec(bytes)
            }
            None => Vec::new(),
        };
        let matter_at = |step: usize| matter.get(step).copied().unwrap_or_default();
        let steps = records.chunks(NEWS).enumerate().map(|(number, step)| News {
            flowing: matter_at(number)[0],
            overflows: matter_at(number)[1] as u32,
            fastest: step[0][0],
            spin: step[0][1],
            swiftest: step[0][2],
            hits: step[1..]
                .iter()
                .filter(|[speed, ..]| *speed > 0.0)
                .map(|[speed, x, y, body]| Knock {
                    body: *body as usize,
                    speed: *speed,
                    place: [*x, *y],
                })
                .collect(),
        });
        Ok(steps.collect())
    }
}

/// Отмечает связи, перекинутые через два звена верёвки: они держат её изгиб.
fn bridge(ties: &[Tie], chained: &[bool], records: &mut [TieRecord]) {
    let end_of = |tie: &Tie| match tie.other {
        End::Body { body, .. } => Some(body),
        End::Anchor(_) => None,
    };
    // Куда ведёт звено, которое начинается у этого узелка, и его номер с единицы.
    let links = ties.iter().zip(chained).enumerate();
    let links = links.filter(|(_, (_, is_link))| **is_link);
    let links: HashMap<usize, (usize, u32)> = links
        .filter_map(|(number, (tie, _))| Some((tie.body, (end_of(tie)?, number as u32 + 1))))
        .collect();
    let own = ties.iter().zip(chained).zip(records);
    for ((tie, _), record) in own.filter(|((_, is_link), _)| !**is_link) {
        let over = links.get(&tie.body).and_then(|(middle, first)| {
            let (end, second) = links.get(middle)?;
            (Some(*end) == end_of(tie)).then_some([*first, *second])
        });
        record.over = over.unwrap_or_default();
    }
}

pub(crate) const fn whole(buffer: &Buffer) -> Slice<'_> {
    Slice { buffer, offset: 0 }
}

fn mismatch(reason: &str) -> PhysicsError {
    PhysicsError::Mismatch(reason.to_owned())
}
