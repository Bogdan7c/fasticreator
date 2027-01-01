//! Связи: верёвка, ткань, пружина, шарнир и мотор держат тела друг за друга или за точку картинки.
use crate::world::Knot;
use bytemuck::{Pod, Zeroable};
use std::ops::Range;

/// Столько связей одно тело помнит порванными: `torn` — число, в котором точно живут двадцать четыре бита.
pub const MOST_OWN_TIES: usize = 24;

/// За что связь держится другим концом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    /// За точку `arm` тела. У узелка она не важна: он сам точка.
    Body { body: usize, arm: [f32; 2] },
    /// За точку картинки: номер в [`crate::Step::anchors`].
    Anchor(usize),
}

essence::essence! {
    enum End { Body { body, arm }, Anchor(place) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TieKind {
    /// Держит расстояние между точками. Нулевое — это шарнир.
    Holds,
    /// Вертит тела друг относительно друга.
    Turns,
}

essence::essence! {
    enum TieKind { Holds, Turns }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tie {
    /// Тело, которому связь принадлежит: оно помнит, порвалась ли она.
    pub body: usize,
    pub arm: [f32; 2],
    pub other: End,
    pub kind: TieKind,
    pub length: f32,
    /// Запись шага, которая связью правит.
    pub bond: usize,
}

essence::essence! {
    struct Tie { body, arm, other, kind, length, bond }
}

/// Узелки одного предмета. Стоят среди тел подряд и после всех твёрдых.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub knots: Range<usize>,
    pub kind: PieceKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PieceKind {
    /// Верёвка. Её связи идут подряд, от конца к концу, и решаются все сразу: длина держится под любым грузом. На
    /// конце, который за что-то держится, узелка нет: туда дотягивается само звено, а нулевая связь не знала бы, в
    /// какую сторону тянуть.
    Cord {
        ties: Range<usize>,
    },
    Cloth,
    /// Мягкое: узелки тянутся к исходной форме. `bond` — запись, которая говорит, как сильно.
    Jelly {
        bond: usize,
    },
}

/// Каковы связи на этом шаге.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bond {
    pub holds: Holds,
    /// Сколько раз в секунду качнулся бы груз. От веса не зависит. Бесконечность — жёстко.
    pub hertz: f32,
    /// Единица — ни одного лишнего качания.
    pub damping: f32,
    /// Во сколько раз связь сейчас длиннее своей длины.
    pub stretch: f32,
    /// Рвётся, когда тянут сильнее. Бесконечность — никогда.
    pub strength: f32,
    /// Мотор: радианов в секунду и сколько у него силы.
    pub speed: f32,
    pub torque: f32,
    /// Насколько надуто мягкое тело: единица — до [`Knot::puff`].
    pub puff: f32,
    /// Короче и длиннее этих долей своей длины мягкая связь не бывает: сильный удар не сложит предмет пополам.
    pub room: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Yes,
    /// Её ещё или уже нет.
    No,
}

impl Bond {
    pub const RIGID: Self = Self {
        holds: Holds::Yes,
        hertz: f32::INFINITY,
        damping: 0.0,
        stretch: 1.0,
        strength: f32::INFINITY,
        speed: 0.0,
        torque: 0.0,
        puff: 0.0,
        room: [0.0, f32::INFINITY],
    };

    pub(crate) fn record(&self) -> BondRecord {
        /// Мягче почти не бывает, а делить на ноль нельзя.
        const LEAST_HERTZ: f32 = 0.01;
        let turns = std::f32::consts::TAU * self.hertz.max(LEAST_HERTZ);
        BondRecord {
            is_on: u32::from(self.holds == Holds::Yes),
            // Жёсткая связь не поддаётся совсем.
            give: if turns.is_finite() { 1.0 / turns } else { 0.0 },
            damping: self.damping.max(0.0),
            stretch: self.stretch.max(0.0),
            strength: if self.strength.is_finite() {
                self.strength.max(0.0)
            } else {
                f32::MAX
            },
            speed: self.speed,
            torque: self.torque.max(0.0),
            puff: self.puff,
            room: self.room.map(|share| share.clamp(0.0, 1e6)),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct BondRecord {
    is_on: u32,
    /// Время, за которое связь отвечает на толчок: единица на частоту в радианах.
    give: f32,
    damping: f32,
    stretch: f32,
    strength: f32,
    speed: f32,
    torque: f32,
    puff: f32,
    room: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct TieRecord {
    body: u32,
    other: u32,
    arm: [f32; 2],
    other_arm: [f32; 2],
    length: f32,
    bond: u32,
    kind: u32,
    /// Какая по счёту среди своих у тела-хозяина.
    place: u32,
    /// Через какие два звена верёвки связь перекинута, считая с единицы: порвётся любое — отпустит и она.
    pub(crate) over: [u32; 2],
}

impl TieRecord {
    const TURNS: u32 = 1;
    pub(crate) const CHAINED: u32 = 2;
    const TO_ANCHOR: u32 = 4;

    pub(crate) fn new(tie: &Tie, is_chained: bool, place: u32) -> Self {
        let (other, other_arm, anchored) = match tie.other {
            End::Body { body, arm } => (body, arm, 0),
            End::Anchor(anchor) => (anchor, [0.0; 2], Self::TO_ANCHOR),
        };
        let turns = if tie.kind == TieKind::Turns {
            Self::TURNS
        } else {
            0
        };
        let chained = if is_chained { Self::CHAINED } else { 0 };
        Self {
            body: tie.body as u32,
            other: other as u32,
            arm: tie.arm,
            other_arm,
            length: tie.length,
            bond: tie.bond as u32,
            kind: turns | chained | anchored,
            place,
            over: [0; 2],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct PieceRecord {
    first: u32,
    count: u32,
    first_tie: u32,
    ties: u32,
    bond: u32,
    kind: u32,
}

impl PieceRecord {
    /// Мир без узелков.
    pub(crate) const NONE: Self = Self {
        first: 0,
        count: 0,
        first_tie: 0,
        ties: 0,
        bond: 0,
        kind: 1,
    };

    pub(crate) fn new(piece: &Piece) -> Self {
        let (ties, bond, kind) = match &piece.kind {
            PieceKind::Cord { ties } => (ties.clone(), 0, 0),
            PieceKind::Cloth => (0..0, 0, 1),
            PieceKind::Jelly { bond } => (0..0, *bond, 2),
        };
        Self {
            first: piece.knots.start as u32,
            count: piece.knots.len() as u32,
            first_tie: ties.start as u32,
            ties: ties.len() as u32,
            bond: bond as u32,
            kind,
        }
    }
}

/// Что шейдер знает об узелке сверх обычного тела.
#[derive(Clone, Copy)]
pub(crate) struct KnotRecord {
    pub(crate) kind: u32,
    pub(crate) spot: [f32; 2],
    pub(crate) puff: [f32; 2],
    pub(crate) around: [u32; 4],
}

impl KnotRecord {
    const KNOT: u32 = 1;
    const PINNED: u32 = 2;
    const DEEP: u32 = 4;

    pub(crate) fn new(knot: Option<&Knot>) -> Self {
        use crate::world::{Depth, Pinned};
        let Some(knot) = knot else {
            return Self {
                kind: 0,
                spot: [0.0; 2],
                puff: [0.0; 2],
                around: [u32::MAX; 4],
            };
        };
        let pinned = if knot.is_pinned == Pinned::Yes {
            Self::PINNED
        } else {
            0
        };
        let deep = if knot.depth == Depth::Deep {
            Self::DEEP
        } else {
            0
        };
        Self {
            kind: Self::KNOT | pinned | deep,
            spot: knot.spot,
            puff: knot.puff,
            around: knot
                .around
                .map(|beside| beside.map_or(u32::MAX, |beside| beside as u32)),
        }
    }
}
