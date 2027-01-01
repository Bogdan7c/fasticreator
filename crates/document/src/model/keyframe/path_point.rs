//! Точка пути по кадру и отрезок между двумя точками.
//!
//! Форма пути и скорость на нём независимы: усы гнут линию, а плавность ключа говорит, какая доля
//! **длины** отрезка пройдена. Поэтому изогнутая линия не меняет скорости, а другая скорость не
//! меняет линии.
use super::KeyValue;
use crate::model::mask::MaskVector;
use property::{Knob, KnobValue};

/// Ближе этого два места — одно и то же, в пикселях проекта.
const SAME_PLACE: f32 = 0.01;
/// На сколько хорд делится отрезок, чтобы измерить его длину. Ошибка — сотые доли пикселя.
const CHORDS: usize = 48;

/// Как путь проходит через точку.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Bend {
    /// Плавно: усы ставятся сами по соседним точкам.
    #[default]
    Smooth,
    /// Углом.
    Corner,
    /// Усы поставлены рукой.
    Free,
}

essence::essence! {
    enum Bend { Smooth, Corner, Free }
}

/// Один из двух усов точки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Whisker {
    /// Со стороны предыдущей точки.
    Arriving,
    /// В сторону следующей.
    Leaving,
}

impl Whisker {
    pub const BOTH: [Self; 2] = [Self::Arriving, Self::Leaving];

    pub const fn other(self) -> Self {
        match self {
            Self::Arriving => Self::Leaving,
            Self::Leaving => Self::Arriving,
        }
    }
}

/// Место в кадре, через которое идёт путь. Усы отсчитываются от самой точки.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PathPoint {
    pub(super) place: MaskVector,
    pub(super) arriving: MaskVector,
    pub(super) leaving: MaskVector,
    pub(super) bend: Bend,
}

essence::essence! {
    struct PathPoint { place, arriving, leaving, bend }
}

impl PathPoint {
    pub fn new(place: MaskVector, bend: Bend) -> Self {
        Self {
            place,
            bend,
            ..Self::default()
        }
    }

    /// Точка с усами, поставленными рукой.
    pub fn free(place: MaskVector, arriving: MaskVector, leaving: MaskVector) -> Self {
        Self {
            place,
            arriving,
            leaving,
            bend: Bend::Free,
        }
    }

    pub const fn place(&self) -> MaskVector {
        self.place
    }

    pub const fn bend(&self) -> Bend {
        self.bend
    }

    /// Ус от точки. Ноль — уса нет.
    pub const fn whisker(&self, side: Whisker) -> MaskVector {
        match side {
            Whisker::Arriving => self.arriving,
            Whisker::Leaving => self.leaving,
        }
    }

    pub(super) const fn whisker_mut(&mut self, side: Whisker) -> &mut MaskVector {
        match side {
            Whisker::Arriving => &mut self.arriving,
            Whisker::Leaving => &mut self.leaving,
        }
    }

    pub(super) fn without_whiskers(self) -> Self {
        Self {
            arriving: MaskVector::ZERO,
            leaving: MaskVector::ZERO,
            ..self
        }
    }

    /// То же место с точностью, которой не видно.
    pub fn is_near(&self, place: MaskVector) -> bool {
        self.place.minus(place).length() < SAME_PLACE
    }

    /// Точка разреза: усы остались от разрезанной линии.
    fn cut(place: MaskVector, arriving: MaskVector, leaving: MaskVector) -> Self {
        let is_line = arriving == MaskVector::ZERO && leaving == MaskVector::ZERO;
        Self {
            bend: if is_line { Bend::Corner } else { Bend::Free },
            ..Self::free(place, arriving, leaving)
        }
    }
}

impl KeyValue for PathPoint {
    fn is_finite(&self) -> bool {
        let parts = [self.place, self.arriving, self.leaving];
        parts
            .iter()
            .all(|part| part.x.is_finite() && part.y.is_finite())
    }

    fn blended(&self, next: &Self, progress: f32) -> Self {
        Self::new(Span::between(self, next).at_share(progress), Bend::Corner)
    }

    fn within(&self, knob: &Knob) -> Option<Self> {
        let accepted = knob.accepted(&KnobValue::from(self.place))?;
        let &[x, y] = accepted.vector()? else {
            return None;
        };
        Some(Self {
            place: MaskVector::new(x, y),
            ..*self
        })
    }

    fn as_knob(&self) -> KnobValue {
        self.place.into()
    }

    fn from_knob(value: &KnobValue) -> Option<Self> {
        let &[x, y] = value.vector()? else {
            return None;
        };
        Some(Self::new(MaskVector::new(x, y), Bend::Corner))
    }

    fn turned(&self) -> Self {
        Self {
            arriving: self.leaving,
            leaving: self.arriving,
            ..*self
        }
    }

    fn met(&self, next: &Self) -> Option<Self> {
        self.is_near(next.place).then_some(Self {
            leaving: next.leaving,
            ..*self
        })
    }

    /// Линия по обе стороны разреза та же, что была.
    fn divided(&self, next: &Self, progress: f32) -> [Self; 3] {
        let span = Span::between(self, next);
        if span.is_line() {
            let middle = Self::new(span.at_share(progress), Bend::Corner);
            return [*self, middle, *next];
        }
        // Проскок за концы линией не выразить: точка встаёт на ближайший конец.
        let at = span.parameter(progress.clamp(0.0, 1.0));
        let [start, first, second, end] = span.0;
        // Построение де Кастельжо.
        let (a, b, c) = (
            start.toward(first, at),
            first.toward(second, at),
            second.toward(end, at),
        );
        let (d, e) = (a.toward(b, at), b.toward(c, at));
        let middle = d.toward(e, at);
        let (mut before, mut after) = (*self, *next);
        // Ус стал короче: сам по соседям он встал бы иначе, поэтому теперь он ручной.
        for (point, side, tip) in [
            (&mut before, Whisker::Leaving, a.minus(start)),
            (&mut after, Whisker::Arriving, c.minus(end)),
        ] {
            if point.whisker(side) != MaskVector::ZERO {
                *point.whisker_mut(side) = tip;
                point.bend = Bend::Free;
            }
        }
        let middle = Self::cut(middle, d.minus(middle), e.minus(middle));
        [before, middle, after]
    }
}

/// Отрезок пути: начало, две управляющие точки и конец.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span([MaskVector; 4]);

impl Span {
    pub fn between(from: &PathPoint, to: &PathPoint) -> Self {
        let first = from.place.plus(from.leaving);
        Self([from.place, first, to.place.plus(to.arriving), to.place])
    }

    /// Точка кривой. `at` идёт от 0 до 1, но не с ровной скоростью.
    pub fn at(&self, at: f32) -> MaskVector {
        let [start, first, second, end] = self.0;
        let rest = 1.0 - at;
        let part = |point: MaskVector, weight: f32| point.times(weight);
        part(start, rest * rest * rest)
            .plus(part(first, 3.0 * rest * rest * at))
            .plus(part(second, 3.0 * rest * at * at))
            .plus(part(end, at * at * at))
    }

    /// Усов нет: это прямая, и делить её на хорды незачем.
    pub fn is_line(&self) -> bool {
        let [start, first, second, end] = self.0;
        first == start && second == end
    }

    /// Место, где пройдена доля длины `share`. За концами путь продолжается по прямой: плавность
    /// ключа вправе проскочить цель.
    pub(super) fn at_share(&self, share: f32) -> MaskVector {
        let [start, first, second, end] = self.0;
        if self.is_line() {
            return start.toward(end, share);
        }
        if (0.0..=1.0).contains(&share) {
            return self.at(self.parameter(share));
        }
        let length = self.lengths()[CHORDS];
        let direction = |candidates: [MaskVector; 3]| {
            let mut candidates = candidates.into_iter();
            let known = candidates.find(|way| way.length() > SAME_PLACE);
            known.map_or(MaskVector::ZERO, |way| way.times(1.0 / way.length()))
        };
        if share < 0.0 {
            let way = direction([first.minus(start), second.minus(start), end.minus(start)]);
            start.plus(way.times(share * length))
        } else {
            let way = direction([end.minus(second), end.minus(first), end.minus(start)]);
            end.plus(way.times((share - 1.0) * length))
        }
    }

    pub fn length(&self) -> f32 {
        let [start, .., end] = self.0;
        if self.is_line() {
            end.minus(start).length()
        } else {
            self.lengths()[CHORDS]
        }
    }

    /// Пройденная длина к концу каждой хорды.
    fn lengths(&self) -> [f32; CHORDS + 1] {
        let mut lengths = [0.0; CHORDS + 1];
        let mut last = self.0[0];
        for chord in 1..=CHORDS {
            let place = self.at(chord as f32 / CHORDS as f32);
            lengths[chord] = lengths[chord - 1] + place.minus(last).length();
            last = place;
        }
        lengths
    }

    /// Параметр кривой, при котором пройдена доля длины `share`.
    fn parameter(&self, share: f32) -> f32 {
        let lengths = self.lengths();
        let wanted = share * lengths[CHORDS];
        let chord = lengths.partition_point(|length| *length < wanted);
        let Some(before) = chord.checked_sub(1) else {
            return 0.0;
        };
        let (from, to) = (lengths[before], lengths[chord.min(CHORDS)]);
        let inside = if to > from {
            (wanted - from) / (to - from)
        } else {
            0.0
        };
        ((before as f32 + inside) / CHORDS as f32).min(1.0)
    }
}
