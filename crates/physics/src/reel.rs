//! Посчитанное, которое не покидает видеопамять: лента с местами тел и снимки состояния.
use crate::{PhysicsError, Result, gas::KeptGas, shatter::CELL_BYTES, solver::PATIENCE};
use gpu::{Buffer, Gpu, Purpose, Slice};

/// Лента: где стояло каждое тело после каждого из шагов подряд. Лежит в видеопамяти, и рисование читает её там же.
#[derive(Clone)]
pub struct Reel {
    pub(crate) records: Buffer,
    pub(crate) bodies: usize,
    pub(crate) steps: usize,
    /// Клетки осколков: по ним разбитое рисуют. Узор у предмета один на всё падение, поэтому он общий у всех шагов.
    pub(crate) cells: Option<Buffer>,
    /// Места крупинок вещества: по числу на крупинку, две половины — доли сетки.
    pub(crate) grains: Option<(Buffer, usize)>,
    /// Дым: по числу на две клетки, слой за слоем.
    pub(crate) gas: Option<(Buffer, usize)>,
    /// Круги на воде: так же.
    pub(crate) waves: Option<(Buffer, usize)>,
}

/// Полное состояние всех тел после какого-то шага. Лежит в видеопамяти: с него расчёт продолжают.
#[derive(Clone)]
pub struct Snapshot {
    pub(crate) states: Buffer,
    /// Где что треснуло и какие осколки уже отлетели.
    pub(crate) broken: Option<[Buffer; 2]>,
    /// Крупинки вещества со всеми их скоростями.
    pub(crate) grains: Option<Buffer>,
    /// Воздух и дым.
    pub(crate) gas: Option<KeptGas>,
    /// Высота воды и скорость, с которой она меняется.
    pub(crate) waves: Option<Buffer>,
}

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
    /// Байтов на крупинку после одного шага.
    pub const GRAIN: usize = size_of::<u32>();

    /// `shards` — сколько в мире осколков, разбитых и ещё нет.
    pub fn new(gpu: &Gpu, bodies: usize, steps: usize, shards: usize) -> Result<Self> {
        let storage = |bytes: usize| gpu.create_storage(Purpose::Simulation, bytes as u64);
        let cells = (shards > 0).then(|| storage(shards * CELL_BYTES));
        // В мире из одного вещества место стоит за телом, которого нет.
        let bodies = bodies.max(1);
        Ok(Self {
            records: storage(bodies * steps * Self::RECORD)?,
            bodies,
            steps,
            cells: cells.transpose()?,
            grains: None,
            gas: None,
            waves: None,
        })
    }

    /// Та же лента с местом под крупинки вещества: по числу на каждую после каждого шага.
    pub fn with_grains(self, gpu: &Gpu, count: usize) -> Result<Self> {
        let bytes = (count * self.steps * Self::GRAIN) as u64;
        let records = gpu.create_storage(Purpose::Simulation, bytes)?;
        Ok(Self {
            grains: Some((records, count)),
            ..self
        })
    }

    /// Та же лента с местом под дым: `words` чисел после каждого шага, см. [`crate::Air::words`].
    pub fn with_gas(self, gpu: &Gpu, words: usize) -> Result<Self> {
        let bytes = (words * self.steps * size_of::<u32>()) as u64;
        let records = gpu.create_storage(Purpose::Simulation, bytes)?;
        Ok(Self {
            gas: Some((records, words)),
            ..self
        })
    }

    /// Та же лента с местом под круги на воде: `words` чисел после каждого шага, см. [`crate::Pond::words`].
    pub fn with_waves(self, gpu: &Gpu, words: usize) -> Result<Self> {
        let bytes = (words * self.steps * size_of::<u32>()) as u64;
        let records = gpu.create_storage(Purpose::Simulation, bytes)?;
        Ok(Self {
            waves: Some((records, words)),
            ..self
        })
    }

    /// Высоты воды: в каждом числе две соседние клетки, по половине на каждую. Младшие пятнадцать бит — высота со знаком в
    /// долях от [`crate::Pond::HIGHEST`], старший — стоит ли в клетке тело.
    pub fn waves(&self) -> Option<&Buffer> {
        self.waves.as_ref().map(|(records, _)| records)
    }

    /// Дым: в каждом числе две соседние клетки, по половине на каждую. Половина — корень из густоты, а у огня её байты делят
    /// густота и жар.
    pub fn gas(&self) -> Option<&Buffer> {
        self.gas.as_ref().map(|(records, _)| records)
    }

    /// Места крупинок: в каждом числе две половины — доли ширины и высоты сетки; одни единицы — крупинки нет.
    pub fn grains(&self) -> Option<&Buffer> {
        self.grains.as_ref().map(|(records, _)| records)
    }

    /// Клетки осколков: на каждый — запись в [`CELL_RECORDS`] четвёрок чисел.
    pub const fn cells(&self) -> Option<&Buffer> {
        self.cells.as_ref()
    }

    pub const fn records(&self) -> &Buffer {
        &self.records
    }

    pub const fn bodies(&self) -> usize {
        self.bodies
    }

    pub fn bytes(&self) -> u64 {
        let cells = self.cells.as_ref().map_or(0, Buffer::size);
        let others = [self.grains(), self.gas(), self.waves()]
            .into_iter()
            .flatten();
        let others: u64 = others.map(Buffer::size).sum();
        (self.bodies * self.steps * Self::RECORD) as u64 + cells + others
    }
}

impl Snapshot {
    pub const fn states(&self) -> &Buffer {
        &self.states
    }

    /// Сколько видеопамяти занимают вещество, дым и волны снимка: у остального счёт идёт на килобайты.
    pub fn flow_bytes(&self) -> u64 {
        let gas = self.gas.as_ref().map_or(0, KeptGas::bytes);
        let others = [&self.grains, &self.waves].into_iter().flatten();
        others.map(Buffer::size).sum::<u64>() + gas
    }
}
