//! Разрушение: предмет, который бьётся, запас его осколков и проходы резки между шагами расчёта.
//!
//! Решает видеокарта: сильно ли тряхнуло, как легли трещины и что отлетело. Процессор только оставляет под осколки место и
//! ставит проходы в очередь; узнаёт он, как и раньше, одни удары.
use crate::{
    PhysicsError, Result,
    form::Form,
    solver::{Setup, whole},
    world::State,
};
use bytemuck::{Pod, Zeroable, bytes_of};
use gpu::{Buffer, Computation, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose};
use std::ops::Range;

const SHATTER: &str = concat!(
    include_str!("shaders/shatter.wgsl"),
    include_str!("shaders/shape.wgsl"),
);

/// Осколков у одного предмета не больше стольких: столько места под них в шейдере. То же число — `MOST_SHARDS` там.
pub const MOST_SHARDS: usize = 256;
/// Сторон у осколка: `MOST_SIDES`.
const MOST_SIDES: usize = 12;
/// Записей на осколок: заголовок и стороны. `CELL` в `shape.wgsl`.
pub const CELL_RECORDS: usize = MOST_SIDES + 1;
pub(crate) const CELL_BYTES: usize = CELL_RECORDS * size_of::<[f32; 4]>();
const CRACK_BYTES: u64 = 48;
/// Клеток поля в группе прохода `hollow`.
const HOLLOW: u32 = 8;
const GROUP: u32 = 64;
const CARVE_GROUP: u32 = 16;

/// Тело, которое бьётся.
#[derive(Clone, Debug, PartialEq)]
pub struct Brittle {
    pub whole: usize,
    /// Тела, которые станут осколками: пока целое цело, их нет. Запись шага у них та же, что у целого.
    pub shards: Range<usize>,
    pub grain: Grain,
    /// Другое число — другой узор.
    pub seed: u32,
}

essence::essence! {
    struct Brittle { whole, shards, grain, seed }
}

/// Как ложатся трещины.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grain {
    /// Лучи и кольца от удара.
    Glass,
    /// Куски во все стороны, у удара мельче.
    Stone,
    /// Длинные щепки вдоль предмета.
    Wood,
}

essence::essence! {
    enum Grain { Glass, Stone, Wood }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BrittleRecord {
    whole: u32,
    first: u32,
    count: u32,
    grain: u32,
    seed: u32,
    form: u32,
    rest: u32,
    unused: u32,
    light: f32,
    nimble: f32,
    padding: [f32; 2],
    bounds: [[f32; 2]; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Order {
    step: u32,
    told: u32,
    bodies: u32,
    moments: u32,
    brittles: u32,
    is_rebuilt: u32,
}

/// Собранные проходы резки.
pub(crate) struct Tools {
    judge: ComputePipeline,
    sow: ComputePipeline,
    carve: ComputePipeline,
    part: ComputePipeline,
    hollow: ComputePipeline,
    edge: ComputePipeline,
    carry: ComputePipeline,
}

/// Буферы расчёта, которые резка меняет или читает.
pub(crate) struct Table<'a> {
    pub(crate) forms: &'a Buffer,
    pub(crate) points: &'a Buffer,
    pub(crate) fields: &'a Buffer,
    pub(crate) bodies: &'a Buffer,
    pub(crate) moments: &'a Buffer,
    pub(crate) states: &'a Buffer,
    pub(crate) told: &'a Buffer,
}

/// Какой шаг сейчас режут.
#[derive(Clone, Copy)]
pub(crate) struct At {
    pub(crate) step: u32,
    pub(crate) told: u32,
    pub(crate) moments: u32,
}

/// Осталась ли у кого-нибудь после удара часть предмета. Нет — её форму не считают.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Remains {
    Something,
    Nothing,
}

/// Всё, что мир помнит о трещинах. У мира, где бить нечего, здесь пустышки: расчёт читает их всегда.
pub(crate) struct Shards {
    pub(crate) fates: Buffer,
    pub(crate) cells: Buffer,
    kit: Option<Kit>,
    bodies: usize,
}

/// Буферы, нужные только самой резке.
struct Kit {
    records: Buffer,
    cracks: Buffer,
    before: Buffer,
    seeds: Buffer,
    beside: Buffer,
    brittles: u32,
    /// Групп на самое широкое поле остатка.
    field: [u32; 2],
}

/// Формы и записи тел мира вместе с теми, что понадобятся осколкам.
pub(crate) struct Reserve {
    /// Номер бьющегося предмета и вид тела: 8 — осколок, 16 — целое.
    pub(crate) roles: Vec<Option<(u32, u32)>>,
    /// Какая форма досталась осколку.
    pub(crate) forms: Vec<Form>,
    pub(crate) form_of: Vec<Option<u32>>,
    records: Vec<BrittleRecord>,
    shards: usize,
}

impl Reserve {
    /// Проверяет предметы и ставит их формы после форм мира.
    pub(crate) fn of(setup: &Setup<'_>) -> Result<Self> {
        let bodies = setup.bodies.len();
        let mut reserve = Self {
            roles: vec![None; bodies],
            forms: Vec::new(),
            form_of: vec![None; bodies],
            records: Vec::new(),
            shards: 0,
        };
        for (number, brittle) in setup.brittle.iter().enumerate() {
            let Range { start, end } = brittle.shards;
            let is_sound = brittle.whole < bodies
                && end <= bodies
                && (1..=MOST_SHARDS).contains(&brittle.shards.len())
                && !brittle.shards.contains(&brittle.whole);
            let is_free =
                |body: usize| reserve.roles[body].is_none() && setup.bodies[body].knot.is_none();
            if !is_sound || !is_free(brittle.whole) || !brittle.shards.clone().all(is_free) {
                return Err(PhysicsError::Mismatch("осколкам не досталось тел".into()));
            }
            let form = setup.bodies[brittle.whole].form;
            let whole = &setup.forms[form];
            let next = |reserve: &Self| (setup.forms.len() + reserve.forms.len()) as u32;
            let rest = next(&reserve);
            reserve.forms.push(whole.rest());
            reserve.roles[brittle.whole] = Some((number as u32, 16));
            for body in brittle.shards.clone() {
                reserve.form_of[body] = Some(next(&reserve));
                let header = reserve.shards * CELL_RECORDS;
                reserve.forms.push(Form::shard(header as u32 + 1));
                reserve.roles[body] = Some((number as u32, 8));
                reserve.shards += 1;
            }
            reserve.records.push(BrittleRecord {
                whole: brittle.whole as u32,
                first: start as u32,
                count: brittle.shards.len() as u32,
                grain: match brittle.grain {
                    Grain::Glass => 0,
                    Grain::Stone => 1,
                    Grain::Wood => 2,
                },
                seed: brittle.seed,
                form: form as u32,
                rest,
                unused: 0,
                light: 1.0 / whole.area,
                nimble: 1.0 / whole.inertia,
                padding: [0.0; 2],
                bounds: whole.bounds(),
            });
        }
        Ok(reserve)
    }
}

impl Tools {
    pub(crate) fn build(gpu: &Gpu) -> Result<Self> {
        let pipeline = |entry: &str| {
            gpu.create_compute_pipeline(&ComputeSpec {
                label: "shatter.wgsl",
                wgsl: SHATTER,
                entry,
            })
        };
        Ok(Self {
            judge: pipeline("judge")?,
            sow: pipeline("sow")?,
            carve: pipeline("carve")?,
            part: pipeline("part")?,
            hollow: pipeline("hollow")?,
            edge: pipeline("edge")?,
            carry: pipeline("carry")?,
        })
    }
}

impl Shards {
    pub(crate) fn new(gpu: &Gpu, reserve: &Reserve) -> Result<Self> {
        let storage = |bytes: usize| gpu.create_storage(Purpose::Simulation, bytes as u64);
        let bodies = reserve.roles.len();
        if reserve.records.is_empty() {
            return Ok(Self {
                fates: storage(size_of::<[u32; 4]>())?,
                cells: storage(size_of::<[f32; 4]>())?,
                kit: None,
                bodies,
            });
        }
        let sides = reserve.forms.iter().filter_map(Form::field_size);
        let field = sides.fold([1; 2], |most: [u32; 2], size| {
            [most[0].max(size[0]), most[1].max(size[1])]
        });
        Ok(Self {
            fates: storage(bodies * size_of::<u32>())?,
            cells: storage(reserve.shards * CELL_BYTES)?,
            kit: Some(Kit {
                records: gpu.create_geometry(&[bytemuck::cast_slice(&reserve.records)])?,
                cracks: storage(reserve.records.len() * CRACK_BYTES as usize)?,
                before: storage(bodies * size_of::<State>())?,
                seeds: storage(bodies * size_of::<[f32; 2]>())?,
                beside: storage(bodies * MOST_SIDES * size_of::<u32>())?,
                brittles: reserve.records.len() as u32,
                field: field.map(|cells| cells.div_ceil(HOLLOW)),
            }),
            bodies,
        })
    }

    /// Копия всего, что меняется от удара к удару. `None` — в мире нечего бить.
    pub(crate) fn keep(&self, gpu: &Gpu, work: &mut Computation) -> Result<Option<[Buffer; 2]>> {
        let Some(kit) = &self.kit else {
            return Ok(None);
        };
        let copied = |work: &mut Computation, own: &Buffer| -> Result<Buffer> {
            let kept = gpu.create_storage(Purpose::Simulation, own.size())?;
            work.copy(whole(own), whole(&kept), own.size())?;
            Ok(kept)
        };
        Ok(Some([
            copied(work, &kit.cracks)?,
            copied(work, &self.fates)?,
        ]))
    }

    /// Возвращает трещины к снимку. `None` — к целому.
    pub(crate) fn rewind(&self, work: &mut Computation, to: Option<&[Buffer; 2]>) -> Result<()> {
        let Some(kit) = &self.kit else {
            work.clear(&self.fates);
            return Ok(());
        };
        let own = [&kit.cracks, &self.fates];
        match to {
            None => own.into_iter().for_each(|own| work.clear(own)),
            Some(kept) => {
                for (own, kept) in own.into_iter().zip(kept) {
                    work.copy(whole(kept), whole(own), own.size())?;
                }
            }
        }
        Ok(())
    }

    /// Строит узор заново после перемотки: в снимке лежит только место удара.
    pub(crate) fn rebuild(
        &self,
        work: &mut Computation,
        tools: &Tools,
        table: &Table<'_>,
    ) -> Result<()> {
        let at = At {
            step: 0,
            told: 0,
            moments: 0,
        };
        self.record(work, tools, table, &self.order(at, 1), Remains::Something)
    }

    /// Запоминает, как всё летело до шага.
    pub(crate) fn before(&self, work: &mut Computation, states: &Buffer) -> Result<()> {
        if let Some(kit) = &self.kit {
            work.copy(whole(states), whole(&kit.before), kit.before.size())?;
        }
        Ok(())
    }

    /// Бьёт то, что тряхнуло на этом шаге.
    pub(crate) fn after(
        &self,
        work: &mut Computation,
        tools: &Tools,
        table: &Table<'_>,
        (at, remains): (At, Remains),
    ) -> Result<()> {
        let Some(kit) = &self.kit else {
            return Ok(());
        };
        let order = self.order(at, 0);
        self.record(work, tools, table, &order, remains)?;
        let buffers = self.buffers(kit, table);
        run(
            work,
            &tools.carry,
            &buffers,
            &order,
            [self.groups(GROUP), 1, 1],
        )
    }

    const fn order(&self, at: At, is_rebuilt: u32) -> Order {
        let brittles = match &self.kit {
            Some(kit) => kit.brittles,
            None => 0,
        };
        Order {
            step: at.step,
            told: at.told,
            bodies: self.bodies as u32,
            moments: at.moments,
            brittles,
            is_rebuilt,
        }
    }

    const fn groups(&self, size: u32) -> u32 {
        (self.bodies as u32).div_ceil(size)
    }

    fn buffers<'a>(&'a self, kit: &'a Kit, table: &Table<'a>) -> [&'a Buffer; 14] {
        [
            table.forms,
            table.points,
            table.fields,
            table.bodies,
            table.moments,
            table.states,
            &kit.before,
            table.told,
            &kit.records,
            &kit.cracks,
            &self.fates,
            &self.cells,
            &kit.seeds,
            &kit.beside,
        ]
    }

    fn record(
        &self,
        work: &mut Computation,
        tools: &Tools,
        table: &Table<'_>,
        order: &Order,
        remains: Remains,
    ) -> Result<()> {
        let Some(kit) = &self.kit else {
            return Ok(());
        };
        let buffers = self.buffers(kit, table);
        let each = [kit.brittles, 1, 1];
        run(work, &tools.judge, &buffers, order, each)?;
        run(
            work,
            &tools.sow,
            &buffers,
            order,
            [self.groups(GROUP), 1, 1],
        )?;
        let carved = [self.groups(CARVE_GROUP), 1, 1];
        run(work, &tools.carve, &buffers, order, carved)?;
        run(work, &tools.part, &buffers, order, each)?;
        if remains == Remains::Something {
            let [across, down] = kit.field;
            let cells = [across, down, kit.brittles];
            run(work, &tools.hollow, &buffers, order, cells)?;
            run(work, &tools.edge, &buffers, order, each)?;
        }
        Ok(())
    }
}

fn run(
    work: &mut Computation,
    pipeline: &ComputePipeline,
    buffers: &[&Buffer],
    order: &Order,
    groups: [u32; 3],
) -> Result<()> {
    Ok(work.dispatch(&Dispatch {
        pipeline,
        textures: &[],
        buffers,
        parameters: bytes_of(order),
        groups,
    })?)
}
