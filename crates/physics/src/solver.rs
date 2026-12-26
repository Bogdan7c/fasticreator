//! Расчёт на видеокарте: буферы мира, конвейеры и отправка шагов.
use crate::{
    PhysicsError, Result,
    form::{Form, FormKind},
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
use std::sync::Arc;
use std::time::Duration;

const SOLIDS: &str = concat!(
    include_str!("shaders/solids.wgsl"),
    include_str!("shaders/ties.wgsl"),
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
const PULL_BYTES: u64 = 32;
const LEAD_BYTES: u64 = 32;

/// Дольше одна отправка не длится и на самой слабой видеокарте.
const PATIENCE: Duration = Duration::from_secs(10);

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
    passes: [ComputePipeline; 17],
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

/// Отправленные шаги. Их места приходят, когда видеокарта закончит.
pub struct Batch {
    told: Download,
    submission: Submission,
    bodies: usize,
}

impl Solver {
    pub fn new(programs: &Programs, setup: &Setup<'_>) -> Result<Self> {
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
        let shapes = Shapes::of(forms);
        let world = World {
            forms: gpu.create_geometry(&[cast_slice(&shapes.records)])?,
            points: gpu.create_geometry(&[cast_slice(&shapes.points)])?,
            fields: shapes.fields(gpu)?,
            bodies: gpu.create_geometry(&[cast_slice(&fasteners.bodies(setup))])?,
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
        };
        Ok(Self {
            gpu: gpu.clone(),
            pipelines: programs.pipelines.clone(),
            world,
            bodies: bodies.len(),
            forms: forms.len(),
            words,
            moments: bodies.iter().map(|body| body.moment + 1).max().unwrap_or(1),
            bonds: fasteners.bonds,
            anchors: fasteners.anchors,
            pieces: setup.pieces.len(),
        })
    }

    /// Проходит шаги, начиная с состояния `from`: по записи на тело.
    pub fn run(&mut self, from: &[State], steps: &[Step]) -> Result<Batch> {
        if from.len() != self.bodies || steps.is_empty() {
            return Err(mismatch("состояний не столько, сколько тел"));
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
        let weather: Vec<StepRecord> = steps.iter().map(Step::record).collect();
        let moments = steps.iter().flat_map(|step| &step.moments);
        let moments: Vec<MomentRecord> = moments.map(crate::world::Moment::record).collect();
        let weather = self.gpu.create_geometry(&[cast_slice(&weather)])?;
        let moments = self.gpu.create_geometry(&[cast_slice(&moments)])?;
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
        let bytes = (steps.len() * self.bodies * size_of::<State>()) as u64;
        let told = self.gpu.create_storage(Purpose::Simulation, bytes)?;
        let mut work = self.gpu.computation()?;
        work.write(whole(&self.world.states), cast_slice(from))?;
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
            &told,
            &self.world.ties,
            &self.world.fastened,
            &self.world.pieces,
            &bonds,
            &anchors,
            &self.world.pulls,
            &self.world.leads,
        ];
        for step in 0..steps.len() as u32 {
            self.record(&mut work, &buffers, step)?;
        }
        let told = work.download(whole(&told), bytes)?;
        Ok(Batch {
            told,
            submission: work.submit()?,
            bodies: self.bodies,
        })
    }

    /// Записывает один шаг: одним запуском, пока все тела помещаются в группу, иначе проход за проходом. Считают
    /// оба пути одними и теми же функциями.
    fn record(&self, work: &mut Computation, buffers: &[&Buffer], step: u32) -> Result<()> {
        let order = |share: u32| Order {
            first: step,
            steps: 1,
            bodies: self.bodies as u32,
            words: self.words,
            told: step,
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
        Ok(())
    }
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
}

impl Pipelines {
    const PASSES: [&str; 17] = [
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
    let clips = setup.bodies.iter().map(|body| body.clip + 1).max();
    let clips = clips.unwrap_or(1);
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
                // Первое звено может держаться за картинку: тогда оно принадлежит тому же узелку, что и второе.
                let is_whole = links.windows(2).all(|pair| match pair[0].other {
                    End::Body { body, .. } => body == pair[1].body,
                    End::Anchor(_) => pair[0].body == pair[1].body,
                });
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

    fn bodies(&self, setup: &Setup<'_>) -> Vec<BodyRecord> {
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
                let record = BodyRecord {
                    light: 1.0 / form.area,
                    nimble: 1.0 / form.inertia,
                    form: body.form as u32,
                    clip: body.clip as u32,
                    moment: body.moment as u32,
                    kind: knot.kind,
                    piece: piece.unwrap_or(0) as u32,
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
    fn of(forms: &[Form]) -> Self {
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
    /// Ждёт видеокарту и отдаёт состояния: по списку тел на каждый шаг.
    pub fn read(&self, gpu: &Gpu) -> Result<Vec<Vec<State>>> {
        let bytes = self.told.read(gpu, self.submission, PATIENCE)?;
        let states: Vec<State> = bytemuck::allocation::pod_collect_to_vec(bytes);
        Ok(states.chunks(self.bodies).map(<[State]>::to_vec).collect())
    }
}

const fn whole(buffer: &Buffer) -> Slice<'_> {
    Slice { buffer, offset: 0 }
}

fn mismatch(reason: &str) -> PhysicsError {
    PhysicsError::Mismatch(reason.to_owned())
}
