//! Байткод пачками: одна команда сразу над сотнями чисел.
//!
//! Выбор команды стоит дороже сложения двух чисел, поэтому поодиночке байткод медленный. Здесь команду
//! выбирают один раз на пачку, а числа внутри неё процессор складывает по нескольку сразу.
use crate::{
    Formula, Input, Surroundings,
    graph::{Ask, Id, Op},
    numbers,
};

/// Пачка целиком лежит в самой быстрой памяти процессора. На ответ её размер не влияет, поэтому это не настройка.
const PACK: usize = 256;

/// Откуда команда берёт число.
#[derive(Debug, Clone, Copy)]
enum Source {
    /// Одно на всех.
    Shared(Id),
    /// Своё у каждого элемента.
    Register(u16),
}

#[derive(Debug, Clone, Copy)]
struct Step {
    op: Op,
    sources: [Source; 3],
    to: u16,
}

/// Формула, готовая считаться для многих элементов сразу.
///
/// Работа делится по частоте сама: всё, что не зависит от своих входов элемента, считается один раз.
#[derive(Debug, Clone)]
pub struct Batch<'f> {
    formula: &'f Formula,
    shared: Vec<Id>,
    steps: Vec<Step>,
    answers: Vec<Source>,
    registers: usize,
    /// Входы, свои у каждого элемента, в порядке полос.
    lanes: Vec<Input>,
}

/// Рабочая память. Переживает кадры, чтобы не просить её каждый раз.
#[derive(Debug, Default)]
pub struct Room {
    shared: Vec<f32>,
    registers: Vec<Vec<f32>>,
}

/// Полос или ответов не столько, сколько ждёт формула, или они разной длины.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrongLanes;

impl std::fmt::Display for WrongLanes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the lanes do not match the formula")
    }
}

impl std::error::Error for WrongLanes {}

impl<'f> Batch<'f> {
    /// `lanes` — входы, у каждого элемента свои.
    pub fn new(formula: &'f Formula, lanes: &[Input]) -> Self {
        let ops = &formula.graph.ops;
        let mut is_own = vec![false; ops.len()];
        for (place, op) in ops.iter().enumerate() {
            is_own[place] = match op {
                Op::Input(input) => lanes.contains(&formula.inputs[usize::from(*input)]),
                op => op.sources().any(|source| is_own[source as usize]),
            };
        }
        // После какой операции число больше не нужно. Ответы нужны до конца.
        let mut last_use = vec![0; ops.len()];
        for (place, op) in ops.iter().enumerate() {
            for source in op.sources() {
                last_use[source as usize] = place;
            }
        }
        for answer in &formula.graph.answers {
            last_use[*answer as usize] = usize::MAX;
        }
        let mut registers = vec![0u16; ops.len()];
        let (mut free, mut count) = (Vec::new(), 0u16);
        let (mut shared, mut steps) = (Vec::new(), Vec::new());
        for (place, op) in ops.iter().enumerate() {
            if !is_own[place] {
                shared.push(place as Id);
                continue;
            }
            // Место для ответа берётся до того, как освободятся источники: писать поверх них нельзя.
            let to = free.pop().unwrap_or_else(|| {
                count += 1;
                count - 1
            });
            registers[place] = to;
            let mut sources = [Source::Shared(0); 3];
            for (slot, source) in sources.iter_mut().zip(op.sources()) {
                let own = source as usize;
                *slot = if is_own[own] {
                    if last_use[own] == place {
                        // Второй раз тот же источник освобождать нечего: `x * x`.
                        last_use[own] = usize::MAX;
                        free.push(registers[own]);
                    }
                    Source::Register(registers[own])
                } else {
                    Source::Shared(source)
                };
            }
            steps.push(Step {
                op: *op,
                sources,
                to,
            });
        }
        let answers = formula.graph.answers.iter().map(|answer| {
            let place = *answer as usize;
            if is_own[place] {
                Source::Register(registers[place])
            } else {
                Source::Shared(*answer)
            }
        });
        Self {
            formula,
            shared,
            answers: answers.collect(),
            steps,
            registers: usize::from(count),
            lanes: lanes.to_vec(),
        }
    }

    /// Считает элементы. `lanes` идут в порядке входов, названных при сборке, `answers` — по числу частей
    /// ответа. Большую работу делит на куски и потоки тот, кто её заказывает: полосы для этого и режут.
    pub fn run(
        &self,
        room: &mut Room,
        around: &impl Surroundings,
        lanes: &[&[f32]],
        answers: &mut [&mut [f32]],
    ) -> Result<(), WrongLanes> {
        let count = answers.first().map_or(0, |answer| answer.len());
        let fits = lanes.len() == self.lanes.len()
            && answers.len() == self.answers.len()
            && lanes.iter().all(|lane| lane.len() == count)
            && answers.iter().all(|answer| answer.len() == count);
        if !fits {
            return Err(WrongLanes);
        }
        let ops = &self.formula.graph.ops;
        room.shared.clear();
        room.shared.resize(ops.len(), 0.0);
        for id in &self.shared {
            let place = *id as usize;
            let known = |id: Id| room.shared[id as usize];
            let answer = ops[place].answer(known, |ask| self.formula.ask(around, ask));
            room.shared[place] = answer;
        }
        if room.registers.len() < self.registers {
            room.registers
                .resize_with(self.registers, || vec![0.0; PACK]);
        }
        for from in (0..count).step_by(PACK) {
            let length = PACK.min(count - from);
            for step in &self.steps {
                self.step(step, room, around, lanes, from, length);
            }
            for (answer, source) in answers.iter_mut().zip(&self.answers) {
                let part = &mut answer[from..from + length];
                match room.side(*source, length) {
                    Side::One(value) => part.fill(value),
                    Side::Many(values) => part.copy_from_slice(values),
                }
            }
        }
        Ok(())
    }

    fn step(
        &self,
        step: &Step,
        room: &mut Room,
        around: &impl Surroundings,
        lanes: &[&[f32]],
        from: usize,
        length: usize,
    ) {
        // Ответ никогда не лежит в одном месте с источником, поэтому его можно вынуть на время счёта.
        let mut register = std::mem::take(&mut room.registers[usize::from(step.to)]);
        let to = &mut register[..length];
        let [one, two, three] = step.sources.map(|source| room.side(source, length));
        match step.op {
            Op::Constant(bits) => to.fill(f32::from_bits(bits)),
            Op::Input(place) => {
                let input = self.formula.inputs[usize::from(place)];
                // Своими бывают только входы из `lanes`: так решено при сборке.
                if let Some(lane) = self.lanes.iter().position(|it| *it == input) {
                    to.copy_from_slice(&lanes[lane][from..from + length]);
                }
            }
            Op::Read {
                reference, part, ..
            } => single(to, one, |moment| {
                let ask = Ask::Read {
                    reference,
                    part,
                    moment,
                };
                self.formula.ask(around, ask)
            }),
            Op::Negate(_) => single(to, one, |value| -value),
            Op::Abs(_) => single(to, one, f32::abs),
            Op::Floor(_) => single(to, one, numbers::floor),
            Op::Sqrt(_) => single(to, one, numbers::sqrt),
            Op::Sin(_) => single(to, one, numbers::sin),
            Op::Exp(_) => single(to, one, numbers::exp),
            Op::Ln(_) => single(to, one, numbers::ln),
            Op::Finish(_) => single(to, one, numbers::finish),
            Op::Add(..) => double(to, one, two, |one, two| one + two),
            Op::Subtract(..) => double(to, one, two, |one, two| one - two),
            Op::Multiply(..) => double(to, one, two, |one, two| one * two),
            Op::Divide(..) => double(to, one, two, numbers::divide),
            Op::Atan2(..) => double(to, one, two, numbers::atan2),
            Op::Rand(..) => double(to, one, two, numbers::rand),
            Op::Less(..) => double(to, one, two, numbers::less),
            Op::Equal(..) => double(to, one, two, numbers::equal),
            Op::Select(..) => choose(to, one, two, three),
        }
        room.registers[usize::from(step.to)] = register;
    }
}

/// Сторона действия: одно число на всю пачку или своё у каждого.
#[derive(Clone, Copy)]
enum Side<'a> {
    One(f32),
    Many(&'a [f32]),
}

impl Side<'_> {
    fn at(self, place: usize) -> f32 {
        match self {
            Self::One(value) => value,
            Self::Many(values) => values[place],
        }
    }
}

impl Room {
    fn side(&self, source: Source, length: usize) -> Side<'_> {
        match source {
            Source::Shared(id) => Side::One(self.shared[id as usize]),
            // У лишних источников команды места в памяти может не быть: их никто не прочтёт.
            Source::Register(place) => {
                let register = &self.registers[usize::from(place)];
                Side::Many(register.get(..length).unwrap_or_default())
            }
        }
    }
}

// Каждый вид сторон — свой простой цикл: такие циклы компилятор сам превращает в счёт по нескольку чисел.
#[inline(always)]
fn single(to: &mut [f32], one: Side<'_>, act: impl Fn(f32) -> f32) {
    match one {
        Side::One(value) => to.fill(act(value)),
        Side::Many(values) => {
            for (to, value) in to.iter_mut().zip(values) {
                *to = act(*value);
            }
        }
    }
}

#[inline(always)]
fn double(to: &mut [f32], one: Side<'_>, two: Side<'_>, act: impl Fn(f32, f32) -> f32) {
    match (one, two) {
        (Side::One(one), Side::One(two)) => to.fill(act(one, two)),
        (Side::One(one), Side::Many(two)) => single(to, Side::Many(two), |two| act(one, two)),
        (Side::Many(one), Side::One(two)) => single(to, Side::Many(one), |one| act(one, two)),
        (Side::Many(one), Side::Many(two)) => {
            for ((to, one), two) in to.iter_mut().zip(one).zip(two) {
                *to = act(*one, *two);
            }
        }
    }
}

fn choose(to: &mut [f32], condition: Side<'_>, then: Side<'_>, other: Side<'_>) {
    if let Side::One(condition) = condition {
        // Решение одно на всех: копируется готовая сторона.
        let chosen = if condition != 0.0 { then } else { other };
        return single(to, chosen, |value| value);
    }
    for (place, to) in to.iter_mut().enumerate() {
        *to = numbers::select(condition.at(place), then.at(place), other.at(place));
    }
}
