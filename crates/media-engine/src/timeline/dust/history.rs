//! История расчёта: записи всех шагов от начала и отпечаток каждого вместе со всем, что было до него.
//!
//! По отпечатку видно, годится ли готовое состояние: поправили ключ на пятой секунде — всё, что посчитано до неё,
//! остаётся, а дальше отпечатки другие. Следить за правками отдельно не нужно.
use super::{
    DustForce, DustMeeting, DustOrigin, DustPush, DustSource, DustStep, Guide, LandingKind,
    MOST_FORCES, Moment, Sight, SightRole,
};
use crate::time::MediaTime;
use crate::timeline::{dust::STEPS_PER_SECOND, print_of};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

/// Все силы шага, парами строк: место, радиус, сила; вид и направление.
type Forces = [[f32; 4]; MOST_FORCES * 2];

/// Запись шага без сил. Поля те же, что в начале `Step` в `dust_step.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Record {
    /// Номер первой рождённой, их число, номер шага, сколько сил.
    births: [u32; 4],
    /// Место, поворот, вид источника.
    origin: [f32; 4],
    /// Половины сторон, половина толщины, расстояние до глаза; ноль — площадь от глубины не зависит.
    sides: [f32; 4],
    /// Направление и разлёт в радианах, скорость, её разброс.
    launch: [f32; 4],
    /// Жизнь, её разброс; возвращаются ли улетевшие за край источника; сколько первых сил ездят вместе с облаком.
    life: [f32; 4],
    /// Ветер, сопротивление, тяжесть вниз.
    air: [f32; 4],
    /// Скорость завихрений, частота, их время; тяжесть вправо.
    swirl: [f32; 4],
    /// Чужая фигура. Здесь — её отпечаток и номер в списке, а при отправке — места её чисел: первый отрезок, их число,
    /// место первой длины и строка перевода за телом.
    guide: [u32; 4],
    /// Точка облака → точка кадра: поворот и рост.
    laid: [f32; 4],
    /// Сдвиг, где в толще стоит предмет, расстояние до глаза.
    shift: [f32; 4],
    /// Вид касания, отскок, цепкость, доля толчка.
    landing: [f32; 4],
    /// Сколько тают, сколько лежат, как рассыпаны, насколько в глубину касаются.
    staying: [f32; 4],
    /// Силуэты до и после шага: здесь отпечатки, а при отправке — места полей и доля пути между ними.
    sights: [u32; 4],
    /// Картинка, с которой летят: отпечаток, а при отправке — место поля.
    born_on: [u32; 4],
}

/// Запись шага целиком, как её читает видеокарта.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ToldStep {
    record: Record,
    forces: Forces,
}

#[cfg(test)]
impl ToldStep {
    /// Сколько сил действует на этом шаге.
    pub(super) const fn acting(&self) -> u32 {
        self.record.births[3]
    }
}

/// Такого поля нет: предмета в этот момент не видно. То же число — в шейдере.
const NO_FIELD: u32 = u32::MAX;

impl ToldStep {
    /// Отпечатки силуэтов, которые нужны шагу.
    pub(crate) fn sights(&self) -> impl Iterator<Item = u64> {
        let pair = |[low, high]: [u32; 2]| u64::from(low) | u64::from(high) << 32;
        let [a, b, c, d] = self.record.sights;
        let [low, high, ..] = self.record.born_on;
        [pair([a, b]), pair([c, d]), pair([low, high])]
            .into_iter()
            .filter(|print| *print != 0)
    }

    /// Строк в записи: столько же, сколько у `Step` в шейдере.
    pub(crate) const LINES: usize = size_of::<Self>() / size_of::<[f32; 4]>();

    /// Где среди чисел лежит чужая фигура этого шага.
    pub(crate) const fn guide_place(&self) -> [u32; 4] {
        self.record.guide
    }

    pub(crate) const fn move_guide(&mut self, place: [u32; 4]) {
        self.record.guide = place;
    }

    /// Ставит вместо отпечатков места полей в видеопамяти.
    pub(crate) fn settle(&mut self, place: impl Fn(u64) -> Option<u32>) {
        let find = |low: u32, high: u32| {
            let print = u64::from(low) | u64::from(high) << 32;
            (print != 0)
                .then(|| place(print))
                .flatten()
                .unwrap_or(NO_FIELD)
        };
        let [a, b, c, d] = self.record.sights;
        // Силуэты стоят на чётных шагах, а частица приходит к концу своего.
        let share = if self.record.births[2].is_multiple_of(2) {
            0.5_f32
        } else {
            1.0
        };
        self.record.sights = [find(a, b), find(c, d), share.to_bits(), 0];
        let [low, high, ..] = self.record.born_on;
        self.record.born_on = [find(low, high), 0, 0, 0];
    }
}

#[derive(Debug, Default)]
pub(crate) struct History {
    steps: Vec<Record>,
    /// Силы и номер шага, с которого они такие: меняются они редко, а места занимают больше всего.
    forces: Vec<(u32, Forces)>,
    prints: Vec<u64>,
    guides: Vec<(Arc<Guide>, u64)>,
    /// Шаги, на которых облако или его источник ведёт физика. Самих поз здесь нет: они держали бы в видеопамяти всю ленту
    /// расчёта. Их спрашивают снова, когда шаг считают.
    led: BTreeSet<u32>,
    /// Силуэты, которые встречались: по отпечатку — кто это и когда его таким видно.
    sights: HashMap<u64, Sight>,
    /// Сколько частиц родилось бы к этому шагу, если бы они бывали дробными.
    poured: f64,
}

impl History {
    /// Достраивает записи до шага `count`, не включая его.
    /// `print` отвечает, каким видно соседа в этот момент; ноль — его там нет.
    pub(crate) fn reach(
        &mut self,
        source: &dyn DustSource,
        print: &mut dyn FnMut(SightRole, MediaTime) -> u64,
        count: u32,
        shown: Moment<'_>,
    ) {
        while (self.steps.len() as u32) < count {
            let number = self.steps.len() as u32;
            let step = source.step(number, shown);
            self.push(number, &step, print);
        }
    }

    fn push(
        &mut self,
        number: u32,
        step: &DustStep,
        print: &mut dyn FnMut(SightRole, MediaTime) -> u64,
    ) {
        let first = self.born();
        self.poured += (step.rate / STEPS_PER_SECOND as f64).max(0.0) + f64::from(step.burst);
        let count = (self.poured.floor() as u32).wrapping_sub(first);
        let forces: Vec<&DustForce> = step.forces.iter().chain(&step.outer).collect();
        let acting = forces.len().min(MOST_FORCES);
        let mut record = Record {
            births: [first, count, number, acting as u32],
            guide: self.guide(&step.origin),
            ..record(number, step)
        };
        if let Some(meeting) = &step.meeting {
            let mut seen = |role, at| {
                let print = print(role, at);
                self.sights.insert(print, Sight { print, role, at });
                [print as u32, (print >> 32) as u32]
            };
            let [from, to] = [meeting.from, meeting.to].map(|at| seen(SightRole::Obstacle, at));
            record.sights = [from[0], from[1], to[0], to[1]];
            if matches!(
                step.origin,
                DustOrigin::PictureEdge | DustOrigin::PictureInside
            ) {
                let [low, high] = seen(SightRole::Birthplace, meeting.from);
                record.born_on = [low, high, 0, 0];
            }
        }
        let forces = told_forces(&forces);
        if self.forces.last().is_none_or(|(_, last)| *last != forces) {
            self.forces.push((number, forces));
        }
        let mut print = mixed(self.print(number), bytemuck::bytes_of(&record));
        let lead = step.origin.guide().and_then(|guide| guide.lead());
        if lead.is_some() || step.ride.is_some() {
            self.led.insert(number);
            print = mixed(print, &print_of(&(lead, &step.ride)).to_le_bytes());
        }
        let print = mixed(print, bytemuck::cast_slice(&forces[..acting * 2]));
        self.steps.push(record);
        self.prints.push(print);
    }

    /// Чужая фигура хранится один раз, сколько бы шагов по ней ни шло.
    fn guide(&mut self, origin: &DustOrigin) -> [u32; 4] {
        let Some(guide) = origin.guide() else {
            return [0; 4];
        };
        let is_same = |known: &Arc<Guide>| Arc::ptr_eq(known, guide) || known.looks_like(guide);
        // Ищем с конца: фигура почти всегда та же, что на прошлом шаге.
        let known = self.guides.iter().rposition(|(known, _)| is_same(known));
        let place = known.unwrap_or_else(|| {
            let print = mixed(0, bytemuck::cast_slice(guide.segments()));
            let own = match guide.lead() {
                Some(_) => Arc::new(guide.at_rest()),
                None => guide.clone(),
            };
            self.guides.push((own, print));
            self.guides.len() - 1
        });
        let print = self.guides[place].1;
        [print as u32, (print >> 32) as u32, place as u32, 0]
    }

    /// Шаги из `from..to`, которые ведёт физика.
    pub(crate) fn led(&self, from: u32, to: u32) -> Vec<u32> {
        self.led.range(from..to).copied().collect()
    }

    /// Сколько частиц родилось за все известные шаги.
    fn born(&self) -> u32 {
        self.steps.last().map_or(0, |last| {
            let [first, count, ..] = last.births;
            first.wrapping_add(count)
        })
    }

    /// Сколько частиц родилось за первые `count` шагов.
    pub(crate) fn born_by(&self, count: u32) -> u32 {
        self.steps
            .get(count as usize)
            .map_or_else(|| self.born(), |next| next.births[0])
    }

    /// Отпечаток состояния после первых `count` шагов.
    pub(crate) fn print(&self, count: u32) -> u64 {
        let last = (count as usize).checked_sub(1);
        last.and_then(|last| self.prints.get(last))
            .copied()
            .unwrap_or(0)
    }

    /// Кто это и когда его таким видно.
    pub(crate) fn sight(&self, print: u64) -> Option<Sight> {
        self.sights.get(&print).copied()
    }

    /// Шаги `from..to` для видеокарты и числа чужих фигур, которые им нужны.
    pub(crate) fn told(&self, from: u32, to: u32) -> (Vec<ToldStep>, Vec<[f32; 4]>) {
        let mut acting = self.forces.partition_point(|(since, _)| *since <= from);
        let mut steps: Vec<_> = (from..to)
            .zip(&self.steps[from as usize..to as usize])
            .map(|(number, record)| {
                while self
                    .forces
                    .get(acting)
                    .is_some_and(|(since, _)| *since <= number)
                {
                    acting += 1;
                }
                let forces = acting.checked_sub(1).map(|at| self.forces[at].1);
                ToldStep {
                    record: *record,
                    forces: forces.unwrap_or_default(),
                }
            })
            .collect();
        let mut numbers: Vec<[f32; 4]> = Vec::new();
        let mut placed: Vec<(u32, [u32; 4])> = Vec::new();
        for step in &mut steps {
            let guide = &mut step.record.guide;
            if *guide == [0; 4] {
                continue;
            }
            let index = guide[2];
            let known = placed.iter().rev().find(|(known, _)| *known == index);
            *guide = known.map(|(_, place)| *place).unwrap_or_else(|| {
                let place = put(&self.guides[index as usize].0, &mut numbers);
                placed.push((index, place));
                place
            });
        }
        if numbers.is_empty() {
            // Список в буфере не бывает пустым.
            numbers.push([0.0; 4]);
        }
        (steps, numbers)
    }
}

/// Кладёт фигуру к числам. Отдаёт место первого отрезка, их число, место первой длины и ноль: её никто не везёт.
fn put(guide: &Guide, numbers: &mut Vec<[f32; 4]>) -> [u32; 4] {
    let first = numbers.len() as u32;
    numbers.extend(guide.segments());
    let lengths = numbers.len() as u32 * 4;
    numbers.extend(guide.reached().chunks(4).map(|part| {
        let mut four = [0.0; 4];
        four[..part.len()].copy_from_slice(part);
        four
    }));
    let count = guide.segments().len() as u32;
    [first, count, lengths, 0]
}

fn record(number: u32, step: &DustStep) -> Record {
    let kind = match &step.origin {
        DustOrigin::Point => 0.0,
        DustOrigin::Line => 1.0,
        DustOrigin::Ellipse => 2.0,
        DustOrigin::Box => 3.0,
        DustOrigin::Edge(_) => 4.0,
        DustOrigin::PictureEdge => 6.0,
        DustOrigin::PictureInside => 7.0,
        DustOrigin::Inside(guide) => {
            // Точки ищут наугад в прямоугольнике вокруг фигуры.
            let [left, top, right, bottom] = guide.bounds();
            return Record {
                origin: [(left + right) / 2.0, (top + bottom) / 2.0, 0.0, 5.0]
                    .map(|number| number as f32),
                sides: [
                    (right - left) / 2.0,
                    (bottom - top) / 2.0,
                    step.depth / 2.0,
                    0.0,
                ]
                .map(|number| number as f32),
                ..without_origin(number, step)
            };
        }
    };
    let ([x, y], [width, height]) = (step.place, step.sides);
    let camera = if step.fills_view { step.camera } else { 0.0 };
    Record {
        origin: [x, y, step.turn_degrees.to_radians(), kind].map(|number| number as f32),
        sides: [width / 2.0, height / 2.0, step.depth / 2.0, camera].map(|number| number as f32),
        ..without_origin(number, step)
    }
}

/// Размеры мельче этого, в пикселях, делить не на что.
const LEAST_SIZE: f64 = 1.0;

fn without_origin(number: u32, step: &DustStep) -> Record {
    let passed = f64::from(number) / STEPS_PER_SECOND as f64;
    let short = |numbers: [f64; 4]| numbers.map(|number| number as f32);
    Record {
        births: [0; 4],
        origin: [0.0; 4],
        sides: [0.0; 4],
        launch: short([
            step.direction_degrees.to_radians(),
            step.spread_degrees.to_radians(),
            step.speed,
            step.speed_random,
        ]),
        life: short([
            step.life.max(0.0),
            step.life_random,
            f64::from(step.wraps),
            step.forces.len() as f64,
        ]),
        air: short([
            step.wind[0],
            step.wind[1],
            step.drag.max(0.0),
            step.gravity[1],
        ]),
        swirl: short([
            step.swirl,
            1.0 / step.swirl_size.max(LEAST_SIZE),
            passed * step.swirl_pace,
            step.gravity[0],
        ]),
        guide: [0; 4],
        sights: [0; 4],
        born_on: [0; 4],
        ..step
            .meeting
            .as_ref()
            .map_or_else(Record::default, |meeting| met(meeting, step.camera))
    }
}

/// Часть записи о встрече с соседями.
fn met(meeting: &DustMeeting, camera: f64) -> Record {
    let short = |numbers: [f64; 4]| numbers.map(|number| number as f32);
    let [a, b, c, d, x, y] = meeting.laid;
    let landing = &meeting.landing;
    let kind = match landing.kind {
        LandingKind::Melts => 1.0,
        LandingKind::Stays => 2.0,
        LandingKind::Bounces => 3.0,
    };
    Record {
        laid: short([a, b, c, d]),
        shift: short([x, y, landing.stands_at, camera]),
        landing: short([kind, landing.bounce, landing.grip, landing.push]),
        staying: short([landing.melts, landing.stays, landing.heap, landing.reach]),
        ..Record::default()
    }
}

fn told_forces(forces: &[&DustForce]) -> Forces {
    let mut told = Forces::default();
    for (lines, force) in told.chunks_mut(2).zip(forces) {
        lines.copy_from_slice(&told_force(force));
    }
    told
}

/// Отпечаток, продолженный этими байтами. Шагов бывают сотни тысяч, поэтому считаем по восемь байтов
/// сразу. По нему же узнают готовые склейки на диске: на любой машине он одинаков.
fn mixed(print: u64, bytes: &[u8]) -> u64 {
    bytes
        .chunks(8)
        .fold(print ^ bytes.len() as u64, |print, part| {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            let print = (print ^ u64::from_le_bytes(word)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            print ^ (print >> 32)
        })
}

fn told_force(force: &DustForce) -> [[f32; 4]; 2] {
    let kind = match force.push {
        DustPush::Attract => 0.0,
        DustPush::Vortex => 1.0,
        DustPush::Blow => 2.0,
    };
    let [x, y] = force.place;
    let radius = force.radius.max(LEAST_SIZE);
    [
        [x, y, radius, force.strength],
        [kind, force.direction_degrees.to_radians(), 0.0, 0.0],
    ]
    .map(|line| line.map(|number| number as f32))
}
