//! Ведёт чужие фигуры и облака частиц за телами физики. Процессор говорит, какое тело кого везёт и какие два шага
//! взять, а места читает и пишет видеокарта — прямо в числа, по которым следом встают копии и летят частицы.
use super::{
    passes::{CARRY, LEAD, Passes},
    rope,
};
use crate::{
    error::Result,
    timeline::{BentLine, Carrier, DustRide, FlatRows, GuideLead, RideScope, TapePiece},
};
use gpu::{Buffer, Compute, Graph, Purpose};

/// Столько записей берёт группа: `workgroup_size` в шейдерах.
const GROUP: usize = 64;
/// Байтов в строке чисел.
const LINE: u64 = 16;
const NOBODY: u32 = u32::MAX;

/// Поля те же, что у `Rider` в `carry.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct RiderRecord {
    rest: [f32; 4],
    before: u32,
    after: u32,
    step: i32,
    released: i32,
    part: f32,
    pixels: f32,
    shift: [f32; 2],
    place: u32,
    unused: [u32; 3],
}

/// Поля те же, что у `Job` в `lead.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct JobRecord {
    to_x: [f32; 4],
    to_y: [f32; 4],
    kind: u32,
    source: u32,
    own: u32,
    place: u32,
}

/// Виды работ: первые числа `lead.wgsl`.
mod kind {
    pub(super) const GUIDE: u32 = 0;
    pub(super) const SOURCE: u32 = 1;
    pub(super) const CLOUD: u32 = 2;
}

/// Тела, чьи записи лежат в одной паре лент.
struct Shelf {
    records: [TapePiece; 2],
    riders: Vec<RiderRecord>,
}

/// Линия, которую гнёт физика, и куда среди чисел лечь её отрезкам и длинам.
struct Way {
    line: BentLine,
    first: usize,
}

/// Где фигура лежит среди чисел: первый отрезок, их число, место первой длины — по одному числу — и строка, с которой
/// начинается перевод за телом; ноль — фигуру не везут.
pub(super) type GuidePlace = [u32; 4];

#[derive(Default)]
pub(super) struct Leads {
    shelves: Vec<Shelf>,
    riders: u32,
    jobs: Vec<JobRecord>,
    ways: Vec<Way>,
}

impl Leads {
    /// `place` — где фигура лежит сейчас. Для хода линии и для перевода отводит новые строки `numbers`.
    pub(super) fn lead_guide(
        &mut self,
        lead: &GuideLead,
        place: GuidePlace,
        numbers: &mut Vec<[f32; 4]>,
    ) -> GuidePlace {
        let [mut first, mut count, mut lengths, _] = place;
        if let Some(line) = &lead.line {
            let segments = rope::way_segments(line);
            first = numbers.len() as u32;
            count = segments as u32;
            lengths = (numbers.len() + segments) as u32 * 4;
            let whole = numbers.len() + segments + segments.div_ceil(4);
            numbers.resize(whole, [0.0; 4]);
            self.ways.push(Way {
                line: line.clone(),
                first: first as usize,
            });
        }
        let (source, own) = (self.rider(&lead.source), self.rider(&lead.own));
        if source == NOBODY && own == NOBODY {
            return [first, count, lengths, 0];
        }
        if numbers.is_empty() {
            // Нулевая строка значит «не везут».
            numbers.push([0.0; 4]);
        }
        let line = numbers.len() as u32;
        numbers.resize(numbers.len() + 2, [0.0; 4]);
        self.add_job(kind::GUIDE, lead.to_frame, [source, own], line);
        [first, count, lengths, line]
    }

    /// `line` — с какой строки начинается запись шага.
    pub(super) fn lead_step(&mut self, ride: &DustRide, line: usize) {
        /// Перевода здесь не нужно: облако описано уже в точках кадра.
        const STILL: FlatRows = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let own = self.ride(&ride.carrier);
        if own == NOBODY {
            return;
        }
        let kind = match ride.scope {
            RideScope::Source => kind::SOURCE,
            RideScope::Cloud => kind::CLOUD,
        };
        self.add_job(kind, STILL, [NOBODY, own], line as u32);
    }

    fn add_job(&mut self, kind: u32, to_frame: FlatRows, [source, own]: [u32; 2], place: u32) {
        let [to_x, to_y] = to_frame.map(|[a, b, shift]| [a, b, shift, 0.0]);
        self.jobs.push(JobRecord {
            to_x,
            to_y,
            kind,
            source,
            own,
            place,
        });
    }

    fn rider(&mut self, carrier: &Option<Carrier>) -> u32 {
        carrier.as_ref().map_or(NOBODY, |own| self.ride(own))
    }

    /// Записывает тело в очередь и говорит, где будет его ответ.
    fn ride(&mut self, Carrier { posture, part }: &Carrier) -> u32 {
        // У части без тела ехать не за кем.
        let Some(bearer) = posture.skeleton.bearers.get(*part).copied().flatten() else {
            return NOBODY;
        };
        let records = [&posture.before, &posture.after].map(|side| side.records.clone());
        let known = self.shelves.iter().position(|own| own.records == records);
        let shelf = known.unwrap_or_else(|| {
            self.shelves.push(Shelf {
                records,
                riders: Vec::new(),
            });
            self.shelves.len() - 1
        });
        let place = self.riders * 2;
        self.riders += 1;
        let [x, y, turn] = bearer.rest;
        self.shelves[shelf].riders.push(RiderRecord {
            rest: [x, y, turn, 0.0],
            before: (posture.before.first + bearer.body) as u32,
            after: (posture.after.first + bearer.body) as u32,
            step: posture.step,
            released: bearer.released,
            part: posture.part,
            pixels: posture.units.pixels,
            shift: posture.units.shift,
            place,
            unused: [0; 3],
        });
        place
    }

    /// Ставит всё записанное по местам. `told` — числа с фигурами, `steps` — записи шагов частиц.
    pub(super) fn run(
        self,
        passes: &mut Passes,
        graph: &mut Graph,
        told: &Buffer,
        steps: Option<&Buffer>,
    ) -> Result<()> {
        for Way { line, first } in &self.ways {
            rope::lay_way(passes, graph, line, (told, *first))?;
        }
        if self.jobs.is_empty() {
            return Ok(());
        }
        let gpu = passes.gpu().clone();
        let rides =
            gpu.create_storage(Purpose::Canvas, u64::from(self.riders.max(1)) * 2 * LINE)?;
        let riders: Vec<&[u8]> = self
            .shelves
            .iter()
            .map(|shelf| bytemuck::cast_slice(&shelf.riders))
            .collect();
        let riders = gpu.create_geometry(&riders)?;
        let mut first = 0;
        for shelf in &self.shelves {
            let count = shelf.riders.len();
            let [before, after] = &shelf.records;
            let (before, after) = (before.buffer()?, after.buffer()?);
            graph.compute(Compute {
                label: "Physics rides".to_owned(),
                pipeline: passes.tool(CARRY, "carry")?,
                inputs: Vec::new(),
                buffers: vec![riders.clone(), before, after, rides.clone()],
                parameters: bytemuck::bytes_of(&[first as u32, count as u32]).to_vec(),
                groups: [count.div_ceil(GROUP) as u32, 1, 1],
            });
            first += count;
        }
        // Шагов у копий нет, но вход шейдера обязан быть занят.
        let steps = match steps {
            Some(steps) => steps.clone(),
            None => gpu.create_storage(Purpose::Canvas, LINE)?,
        };
        graph.compute(Compute {
            label: "Physics leads".to_owned(),
            pipeline: passes.tool(LEAD, "lead")?,
            inputs: Vec::new(),
            buffers: vec![
                gpu.create_geometry(&[bytemuck::cast_slice(&self.jobs)])?,
                rides,
                told.clone(),
                steps,
            ],
            parameters: bytemuck::bytes_of(&(self.jobs.len() as u32)).to_vec(),
            groups: [self.jobs.len().div_ceil(GROUP) as u32, 1, 1],
        });
        Ok(())
    }
}
