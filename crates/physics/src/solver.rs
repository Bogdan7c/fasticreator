//! Расчёт на видеокарте: буферы мира, конвейеры и отправка шагов.
use crate::{
    PhysicsError, Result,
    form::{Form, FormKind},
    world::{Body, MomentRecord, State, Step, StepRecord},
};
use bytemuck::{Pod, Zeroable, bytes_of, cast_slice};
use gpu::{
    Buffer, Computation, ComputePipeline, ComputeSpec, Dispatch, Download, Gpu, Purpose, Slice,
    Submission,
};
use std::time::Duration;

const SOLIDS: &str = include_str!("shaders/solids.wgsl");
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
const LINK_WORDS: u64 = 164;
/// Своих касаний у тела: `OWN`, и байтов на каждое.
const OWN: u64 = 14;
const CONTACT_BYTES: u64 = 56;
const DRAFT_BYTES: u64 = 48;

/// Дольше одна отправка не длится и на самой слабой видеокарте.
const PATIENCE: Duration = Duration::from_secs(10);

/// Собранный мир: формы и тела уже в видеопамяти.
pub struct Solver {
    gpu: Gpu,
    pipelines: Pipelines,
    world: World,
    bodies: usize,
    forms: usize,
    /// Слов в строке таблицы «кто с кем не сталкивается».
    words: u32,
}

struct Pipelines {
    together: ComputePipeline,
    passes: [ComputePipeline; 12],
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
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BodyRecord {
    light: f32,
    nimble: f32,
    form: u32,
    clip: u32,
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
}

/// Отправленные шаги. Их места приходят, когда видеокарта закончит.
pub struct Batch {
    told: Download,
    submission: Submission,
    bodies: usize,
}

impl Solver {
    /// `strangers` — пары клипов, которые проходят друг сквозь друга.
    pub fn new(
        gpu: &Gpu,
        forms: &[Form],
        bodies: &[Body],
        strangers: &[(usize, usize)],
    ) -> Result<Self> {
        if bodies.iter().any(|body| body.form >= forms.len()) || bodies.is_empty() {
            return Err(mismatch("телу не досталось формы"));
        }
        let clips = bodies.iter().map(|body| body.clip + 1).max().unwrap_or(1);
        let words = clips.div_ceil(32);
        let mut table = vec![0_u32; words * clips];
        for (one, other) in strangers {
            for (row, column) in [(one, other), (other, one)] {
                if *row < clips && *column < clips {
                    table[row * words + column / 32] |= 1 << (column % 32);
                }
            }
        }
        let count = bodies.len() as u64;
        let storage = |bytes: u64| gpu.create_storage(Purpose::Simulation, bytes);
        let bodies_record: Vec<BodyRecord> = bodies
            .iter()
            .map(|body| {
                let form = &forms[body.form];
                BodyRecord {
                    light: 1.0 / form.area,
                    nimble: 1.0 / form.inertia,
                    form: body.form as u32,
                    clip: body.clip as u32,
                }
            })
            .collect();
        let shapes = Shapes::of(forms);
        let world = World {
            forms: gpu.create_geometry(&[cast_slice(&shapes.records)])?,
            points: gpu.create_geometry(&[cast_slice(&shapes.points)])?,
            fields: shapes.fields(gpu)?,
            bodies: gpu.create_geometry(&[cast_slice(&bodies_record)])?,
            strangers: gpu.create_geometry(&[cast_slice(&table)])?,
            states: storage(count * size_of::<State>() as u64)?,
            drafts: storage(count * DRAFT_BYTES)?,
            links: storage(count * LINK_WORDS * 4)?,
            contacts: storage(count * OWN * CONTACT_BYTES)?,
        };
        Ok(Self {
            gpu: gpu.clone(),
            pipelines: Pipelines::build(gpu)?,
            world,
            bodies: bodies.len(),
            forms: forms.len(),
            words: words as u32,
        })
    }

    /// Проходит шаги, начиная с состояния `from`: по записи на тело.
    pub fn run(&mut self, from: &[State], steps: &[Step]) -> Result<Batch> {
        if from.len() != self.bodies || steps.is_empty() {
            return Err(mismatch("состояний не столько, сколько тел"));
        }
        if steps.iter().any(|step| step.moments.len() != self.bodies) {
            return Err(mismatch("в шаге не столько записей, сколько тел"));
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
            for next in [
                Pass::Move,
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
}

impl Pipelines {
    const PASSES: [&str; 12] = [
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
