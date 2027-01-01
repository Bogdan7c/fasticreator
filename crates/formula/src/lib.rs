//! Формула на ручке: `Width * 0.5 + 20`.
//!
//! Текст разбирается в дерево ([`tree`]), дерево проверяется на типы и становится программой операций
//! ([`graph`]). Программа не знает, кто её посчитает: процессор — по одному значению ([`Formula::now`]) или
//! пачками ([`Batch`]), либо видеокарта внутри чужого шейдера ([`Formula::wgsl`]). В проекте хранится только
//! текст, поэтому исполнителей можно менять, не трогая сохранённого.
//!
//! Формула всегда кончается: циклов в языке нет, а число операций ограничено. Файлов, сети, часов и чужой
//! памяти для неё не существует, поэтому формулы из чужих шаблонов безопасны.
mod batch;
mod functions;
mod graph;
mod meaning;
mod mistake;
mod numbers;
mod tree;
pub mod wgsl;
mod words;

#[cfg(test)]
mod tests;

pub use batch::{Batch, Room, WrongLanes};
pub use functions::{FUNCTIONS, FunctionHelp};
pub use mistake::{Mistake, MistakeKind, similar};

/// Случайное число от нуля до единицы: то же, что `rand` в формуле и `formula_rand` в шейдере.
pub use numbers::rand as random;

use graph::{Ask, Graph, Op};

/// Версия языка: что значат слова и чему в точности равны ответы.
///
/// Хранится рядом с текстом. Ответы вышедшей версии менять нельзя (их держит тест `answers_are_fixed_forever`):
/// для другого счёта заводят новую версию, а старые формулы продолжают считаться по своей.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Version(u32);

impl Version {
    /// Версия новых формул.
    pub const CURRENT: Self = Self(1);

    /// Версия из файла. `None` — такой эта программа не знает: угадывать чужой счёт нельзя.
    pub const fn known(number: u32) -> Option<Self> {
        if number >= 1 && number <= Self::CURRENT.0 {
            Some(Self(number))
        } else {
            None
        }
    }

    pub const fn number(self) -> u32 {
        self.0
    }
}

/// Длиннее человек не напишет, а чужому файлу незачем занимать разбор: это защита, а не настройка.
const LONGEST_TEXT: usize = 10_000;

/// Что за значение.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Да или нет. Числом это единица или ноль.
    Flag,
    Number,
    /// От двух до четырёх чисел вместе: место, цвет.
    Vector(u8),
}

essence::essence! {
    enum Kind { Flag, Number, Vector(part) }
}

impl Kind {
    pub const fn parts(self) -> usize {
        match self {
            Self::Flag | Self::Number => 1,
            Self::Vector(parts) => parts as usize,
        }
    }

    const fn about(self) -> &'static str {
        match self {
            Self::Flag => "yes or no",
            Self::Number => "one number",
            Self::Vector(2) => "two numbers",
            Self::Vector(3) => "three numbers",
            Self::Vector(_) => "four numbers",
        }
    }
}

/// Другая ручка, на которую ссылается формула.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reference<'a> {
    /// Имя в тексте этой формулы. Какая это ручка, знает владелец; переименование ручки имени не меняет.
    pub name: &'a str,
    pub kind: Kind,
}

/// Одна ли ручка на весь клип или у каждой копии картинки своё значение.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Repeats {
    #[default]
    Once,
    /// Формуле понятны `index` — номер копии с нуля — и `count` — сколько их.
    PerCopy,
}

essence::essence! {
    enum Repeats { Once, PerCopy }
}

/// Слова, которые формула вправе употреблять, кроме функций, `time`, `seed` и `value`.
#[derive(Debug, Clone, Copy)]
pub struct Words<'a> {
    /// Что нужно самой ручке. Того же вида и `value` — её значение без формулы.
    pub own: Kind,
    pub references: &'a [Reference<'a>],
    pub repeats: Repeats,
}

/// Число, которое формула спрашивает снаружи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Input {
    /// Часть значения самой ручки: своего или из ключей.
    Own { part: usize },
    /// Секунды от начала клипа.
    Time,
    /// Число, своё у каждой ручки: с ним одинаковые формулы дрожат по-разному.
    Seed,
    /// Номер копии, считая с нуля.
    Index,
    /// Сколько всего копий.
    Count,
    /// Часть ссылки `number` из [`Words::references`].
    Reference { number: usize, part: usize },
}

/// Откуда формула берёт числа.
pub trait Surroundings {
    fn input(&self, input: Input) -> f32;

    /// Часть ссылки в момент `seconds` от начала клипа.
    fn read(&self, number: usize, part: usize, seconds: f32) -> f32;
}

/// Разобранная формула, готовая считаться.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formula {
    graph: Graph,
    inputs: Vec<Input>,
    kind: Kind,
    version: Version,
}

/// Ответ формулы: числа всегда обычные, без бесконечностей.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Answer {
    parts: [f32; 4],
    count: usize,
}

impl Answer {
    pub fn parts(&self) -> &[f32] {
        &self.parts[..self.count]
    }
}

impl Formula {
    /// Пока версия одна, выбирать по ней нечего; она уже здесь, чтобы ни одна формула не осталась без неё.
    pub fn new(text: &str, words: &Words<'_>, version: Version) -> Result<Self, Mistake> {
        if text.len() > LONGEST_TEXT {
            return Err(Mistake::new(0..text.len(), "The formula is too long"));
        }
        let body = tree::parse(text)?;
        let (graph, inputs) = meaning::build(&body, words)?;
        Ok(Self {
            graph,
            inputs,
            kind: words.own,
            version,
        })
    }

    pub const fn version(&self) -> Version {
        self.version
    }

    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// Что формула спрашивает. Лишнего здесь нет: по этому списку видно, от чего зависит ответ.
    pub fn inputs(&self) -> &[Input] {
        &self.inputs
    }

    /// Свой ли ответ у каждой копии картинки.
    pub fn differs_per_copy(&self) -> bool {
        self.inputs.contains(&Input::Index)
    }

    /// Какие части каких ссылок формула читает в другой момент, без повторов.
    pub fn other_moments(&self) -> Vec<(usize, usize)> {
        let reads = self.graph.ops.iter().filter_map(|op| match op {
            Op::Read {
                reference, part, ..
            } => Some((usize::from(*reference), usize::from(*part))),
            _ => None,
        });
        let all: std::collections::BTreeSet<_> = reads.collect();
        all.into_iter().collect()
    }

    /// Номера ссылок, которые формуле действительно нужны, без повторов.
    pub fn references(&self) -> impl Iterator<Item = usize> {
        let present = self.inputs.iter().filter_map(|input| match input {
            Input::Reference { number, .. } => Some(*number),
            _ => None,
        });
        let moved = self.graph.ops.iter().filter_map(|op| match op {
            Op::Read { reference, .. } => Some(usize::from(*reference)),
            _ => None,
        });
        let all: std::collections::BTreeSet<usize> = present.chain(moved).collect();
        all.into_iter()
    }

    /// Одно значение.
    pub fn now(&self, around: &impl Surroundings) -> Answer {
        let mut known: Vec<f32> = Vec::with_capacity(self.graph.ops.len());
        for op in &self.graph.ops {
            let answer = op.answer(|id| known[id as usize], |ask| self.ask(around, ask));
            known.push(answer);
        }
        let mut parts = [0.0; 4];
        for (part, answer) in parts.iter_mut().zip(&self.graph.answers) {
            *part = known[*answer as usize];
        }
        Answer {
            parts,
            count: self.graph.answers.len(),
        }
    }

    /// Чужое число бывает любым, а программа рассчитана на обычные.
    fn ask(&self, around: &impl Surroundings, ask: Ask) -> f32 {
        numbers::finish(match ask {
            Ask::Input(place) => around.input(self.inputs[usize::from(place)]),
            Ask::Read {
                reference,
                part,
                moment,
            } => around.read(
                usize::from(reference),
                usize::from(part),
                numbers::finish(moment),
            ),
        })
    }
}
