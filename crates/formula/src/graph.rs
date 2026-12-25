//! Программа операций — середина, общая для всех исполнителей.
//!
//! Операции лежат по порядку: каждая ссылается только на прежние. Одинаковое записано один раз, известное
//! заранее посчитано при сборке. Векторы разобраны на числа: их слагаемые почти всегда считаются порознь.
use crate::numbers;
use std::collections::HashMap;

/// Номер операции.
pub(crate) type Id = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Op {
    /// Число битами: так его можно сравнивать и искать.
    Constant(u32),
    /// Место в списке входов формулы.
    Input(u16),
    /// Часть `part` ссылки `reference` в другой момент.
    Read {
        reference: u16,
        part: u8,
        moment: Id,
    },
    Negate(Id),
    Abs(Id),
    Floor(Id),
    Sqrt(Id),
    Sin(Id),
    Exp(Id),
    Ln(Id),
    Finish(Id),
    Add(Id, Id),
    Subtract(Id, Id),
    Multiply(Id, Id),
    Divide(Id, Id),
    Atan2(Id, Id),
    Rand(Id, Id),
    /// Ответ — единица или ноль.
    Less(Id, Id),
    Equal(Id, Id),
    /// Не ноль — второе, ноль — третье. Считаются оба.
    Select(Id, Id, Id),
}

impl Op {
    /// Операции, чей ответ нужен этой.
    pub(crate) fn sources(self) -> impl Iterator<Item = Id> {
        let list = match self {
            Self::Constant(_) | Self::Input(_) => [None; 3],
            Self::Read { moment: one, .. }
            | Self::Negate(one)
            | Self::Abs(one)
            | Self::Floor(one)
            | Self::Sqrt(one)
            | Self::Sin(one)
            | Self::Exp(one)
            | Self::Ln(one)
            | Self::Finish(one) => [Some(one), None, None],
            Self::Add(one, two)
            | Self::Subtract(one, two)
            | Self::Multiply(one, two)
            | Self::Divide(one, two)
            | Self::Atan2(one, two)
            | Self::Rand(one, two)
            | Self::Less(one, two)
            | Self::Equal(one, two) => [Some(one), Some(two), None],
            Self::Select(one, two, three) => [Some(one), Some(two), Some(three)],
        };
        list.into_iter().flatten()
    }

    /// Та же операция с другими номерами источников.
    pub(crate) fn renumbered(self, place: impl Fn(Id) -> Id) -> Self {
        match self {
            Self::Constant(_) | Self::Input(_) => self,
            Self::Read {
                reference,
                part,
                moment,
            } => Self::Read {
                reference,
                part,
                moment: place(moment),
            },
            Self::Negate(one) => Self::Negate(place(one)),
            Self::Abs(one) => Self::Abs(place(one)),
            Self::Floor(one) => Self::Floor(place(one)),
            Self::Sqrt(one) => Self::Sqrt(place(one)),
            Self::Sin(one) => Self::Sin(place(one)),
            Self::Exp(one) => Self::Exp(place(one)),
            Self::Ln(one) => Self::Ln(place(one)),
            Self::Finish(one) => Self::Finish(place(one)),
            Self::Add(one, two) => Self::Add(place(one), place(two)),
            Self::Subtract(one, two) => Self::Subtract(place(one), place(two)),
            Self::Multiply(one, two) => Self::Multiply(place(one), place(two)),
            Self::Divide(one, two) => Self::Divide(place(one), place(two)),
            Self::Atan2(one, two) => Self::Atan2(place(one), place(two)),
            Self::Rand(one, two) => Self::Rand(place(one), place(two)),
            Self::Less(one, two) => Self::Less(place(one), place(two)),
            Self::Equal(one, two) => Self::Equal(place(one), place(two)),
            Self::Select(one, two, three) => Self::Select(place(one), place(two), place(three)),
        }
    }

    /// От перестановки ответ не меняется: `a + b` и `b + a` — одна операция.
    fn in_usual_order(self) -> Self {
        match self {
            Self::Add(one, two) if one > two => Self::Add(two, one),
            Self::Multiply(one, two) if one > two => Self::Multiply(two, one),
            Self::Equal(one, two) if one > two => Self::Equal(two, one),
            other => other,
        }
    }

    /// Ответ одной операции. `known` отдаёт ответы прежних, `ask` — значение извне.
    pub(crate) fn answer(self, known: impl Fn(Id) -> f32, ask: impl FnOnce(Ask) -> f32) -> f32 {
        match self {
            Self::Constant(bits) => f32::from_bits(bits),
            Self::Input(place) => ask(Ask::Input(place)),
            Self::Read {
                reference,
                part,
                moment,
            } => ask(Ask::Read {
                reference,
                part,
                moment: known(moment),
            }),
            Self::Negate(one) => -known(one),
            Self::Abs(one) => known(one).abs(),
            Self::Floor(one) => numbers::floor(known(one)),
            Self::Sqrt(one) => numbers::sqrt(known(one)),
            Self::Sin(one) => numbers::sin(known(one)),
            Self::Exp(one) => numbers::exp(known(one)),
            Self::Ln(one) => numbers::ln(known(one)),
            Self::Finish(one) => numbers::finish(known(one)),
            Self::Add(one, two) => known(one) + known(two),
            Self::Subtract(one, two) => known(one) - known(two),
            Self::Multiply(one, two) => known(one) * known(two),
            Self::Divide(one, two) => numbers::divide(known(one), known(two)),
            Self::Atan2(one, two) => numbers::atan2(known(one), known(two)),
            Self::Rand(one, two) => numbers::rand(known(one), known(two)),
            Self::Less(one, two) => numbers::less(known(one), known(two)),
            Self::Equal(one, two) => numbers::equal(known(one), known(two)),
            Self::Select(one, two, three) => numbers::select(known(one), known(two), known(three)),
        }
    }
}

/// Что программе нужно узнать снаружи.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Ask {
    Input(u16),
    Read {
        reference: u16,
        part: u8,
        moment: f32,
    },
}

/// Программа, которую ещё собирают.
#[derive(Debug, Default)]
pub(crate) struct Draft {
    ops: Vec<Op>,
    known: HashMap<Op, Id>,
}

impl Draft {
    pub(crate) fn len(&self) -> usize {
        self.ops.len()
    }

    pub(crate) fn number(&mut self, value: f32) -> Id {
        self.put(Op::Constant(value.to_bits()))
    }

    /// Число, если оно известно уже сейчас.
    pub(crate) fn constant(&self, id: Id) -> Option<f32> {
        match self.ops.get(id as usize)? {
            Op::Constant(bits) => Some(f32::from_bits(*bits)),
            _ => None,
        }
    }

    pub(crate) fn put(&mut self, op: Op) -> Id {
        let op = self.folded(op.in_usual_order());
        if let Some(id) = self.known.get(&op) {
            return *id;
        }
        let id = self.ops.len() as Id;
        self.ops.push(op);
        self.known.insert(op, id);
        id
    }

    /// Считает операцию сразу, если известны все её источники.
    fn folded(&self, op: Op) -> Op {
        let depends_on_outside = matches!(op, Op::Input(_) | Op::Read { .. } | Op::Constant(_));
        if depends_on_outside || !op.sources().all(|id| self.constant(id).is_some()) {
            return op;
        }
        // Источники проверены строкой выше, а снаружи такая операция ничего не спрашивает.
        let known = |id| self.constant(id).unwrap_or_default();
        Op::Constant(op.answer(known, |_| 0.0).to_bits())
    }

    /// Готовая программа: только то, что нужно ответам.
    pub(crate) fn finish(self, answers: &[Id]) -> Graph {
        let mut is_needed = vec![false; self.ops.len()];
        for answer in answers {
            is_needed[*answer as usize] = true;
        }
        for place in (0..self.ops.len()).rev() {
            if is_needed[place] {
                for source in self.ops[place].sources() {
                    is_needed[source as usize] = true;
                }
            }
        }
        let mut places = vec![0; self.ops.len()];
        let mut ops: Vec<Op> = Vec::new();
        for (place, op) in self.ops.iter().enumerate() {
            if is_needed[place] {
                places[place] = ops.len() as Id;
                ops.push(op.renumbered(|id| places[id as usize]));
            }
        }
        let answers = answers.iter().map(|id| places[*id as usize]).collect();
        Graph { ops, answers }
    }
}

/// Готовая программа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Graph {
    pub(crate) ops: Vec<Op>,
    pub(crate) answers: Vec<Id>,
}
