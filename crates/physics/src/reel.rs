//! Посчитанное, которое не покидает видеопамять: лента с местами тел и снимки состояния.
use crate::{PhysicsError, Result, solver::PATIENCE};
use gpu::{Buffer, Gpu, Purpose, Slice};

/// Лента: где стояло каждое тело после каждого из шагов подряд. Лежит в видеопамяти, и рисование читает её там же.
#[derive(Clone)]
pub struct Reel {
    pub(crate) records: Buffer,
    pub(crate) bodies: usize,
    pub(crate) steps: usize,
}

/// Полное состояние всех тел после какого-то шага. Лежит в видеопамяти: с него расчёт продолжают.
#[derive(Clone)]
pub struct Snapshot(pub(crate) Buffer);

/// Какая запись нужна: из какой ленты, после какого её шага и какого тела.
#[derive(Clone, Copy)]
pub struct Pick<'a> {
    pub reel: &'a Reel,
    pub step: usize,
    pub body: usize,
}

/// Отдаёт несколько записей процессору. Это для ответов о названных телах: рисованию они не нужны, оно читает ленту само.
pub fn pick(gpu: &Gpu, picks: &[Pick<'_>]) -> Result<Vec<[f32; 4]>> {
    if picks.is_empty() {
        return Ok(Vec::new());
    }
    let is_there = |pick: &Pick<'_>| pick.step < pick.reel.steps && pick.body < pick.reel.bodies;
    if !picks.iter().all(is_there) {
        return Err(PhysicsError::Mismatch("такой записи на ленте нет".into()));
    }
    let record = Reel::RECORD as u64;
    let bytes = picks.len() as u64 * record;
    let answer = gpu.create_storage(Purpose::Simulation, bytes)?;
    let mut work = gpu.computation()?;
    for (number, pick) in picks.iter().enumerate() {
        let place = (pick.step * pick.reel.bodies + pick.body) as u64;
        let from = Slice {
            buffer: &pick.reel.records,
            offset: place * record,
        };
        let to = Slice {
            buffer: &answer,
            offset: number as u64 * record,
        };
        work.copy(from, to, record)?;
    }
    let whole = Slice {
        buffer: &answer,
        offset: 0,
    };
    let told = work.download(whole, bytes)?;
    let submission = work.submit()?;
    let told = told.read(gpu, submission, PATIENCE)?;
    Ok(bytemuck::allocation::pod_collect_to_vec(told))
}

impl Reel {
    /// Байтов на тело после одного шага: место, поворот или глубина, порванные связи.
    pub const RECORD: usize = size_of::<[f32; 4]>();

    pub fn new(gpu: &Gpu, bodies: usize, steps: usize) -> Result<Self> {
        let bytes = (bodies * steps * Self::RECORD) as u64;
        Ok(Self {
            records: gpu.create_storage(Purpose::Simulation, bytes)?,
            bodies,
            steps,
        })
    }

    pub const fn records(&self) -> &Buffer {
        &self.records
    }

    pub const fn bodies(&self) -> usize {
        self.bodies
    }

    pub const fn bytes(&self) -> u64 {
        (self.bodies * self.steps * Self::RECORD) as u64
    }
}

impl Snapshot {
    pub const fn states(&self) -> &Buffer {
        &self.0
    }
}
