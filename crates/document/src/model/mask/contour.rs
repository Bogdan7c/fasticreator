//! Замкнутый контур маски: точки с ручками изгиба.

/// Место или направление в пикселях проекта; ось Y направлена вниз.
use crate::model::weight::weighs;
use property::KnobValue;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MaskVector {
    pub x: f32,
    pub y: f32,
}

essence::essence! {
    struct MaskVector { x, y }
}

impl MaskVector {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub(in crate::model) fn toward(self, other: Self, share: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * share;
        Self::new(mix(self.x, other.x), mix(self.y, other.y))
    }

    pub fn plus(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }

    pub fn minus(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }

    pub fn times(self, factor: f32) -> Self {
        Self::new(self.x * factor, self.y * factor)
    }

    /// Та же стрелка, повёрнутая по часовой стрелке.
    pub fn turned(self, degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Self::new(cos * self.x - sin * self.y, sin * self.x + cos * self.y)
    }

    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    pub fn length(self) -> f32 {
        self.x.hypot(self.y)
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl From<MaskVector> for KnobValue {
    fn from(place: MaskVector) -> Self {
        Self::Vector2([place.x, place.y])
    }
}

/// Точка контура. Место — от середины маски, ручки — от самой точки.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContourPoint {
    pub position: MaskVector,
    /// Изгиб со стороны предыдущей точки.
    pub handle_in: MaskVector,
    /// Изгиб в сторону следующей точки.
    pub handle_out: MaskVector,
}

essence::essence! {
    struct ContourPoint { position, handle_in, handle_out }
}

impl ContourPoint {
    pub const fn corner(position: MaskVector) -> Self {
        Self {
            position,
            handle_in: MaskVector::ZERO,
            handle_out: MaskVector::ZERO,
        }
    }

    pub fn is_corner(&self) -> bool {
        self.handle_in == MaskVector::ZERO && self.handle_out == MaskVector::ZERO
    }

    /// Место на стороне от этой точки к `next`; `share` — доля пути.
    pub fn place_toward(&self, next: &Self, share: f32) -> MaskVector {
        let [_, middle, _] = split(*self, *next, share);
        middle.position
    }

    /// Делит сторону от этой точки к `next`: обе её точки с новыми усами и точка между ними.
    pub fn split_toward(&self, next: Self, share: f32) -> [Self; 3] {
        split(*self, next, share)
    }

    pub(in crate::model) fn toward(&self, other: &Self, share: f32) -> Self {
        Self {
            position: self.position.toward(other.position, share),
            handle_in: self.handle_in.toward(other.handle_in, share),
            handle_out: self.handle_out.toward(other.handle_out, share),
        }
    }
}

/// Та же ли точка стоит под номером `index` среди `now`, что стояла среди `was`.
pub(crate) fn keeps_point(now: &[ContourPoint], was: &[ContourPoint], index: usize) -> bool {
    let (Some(point), Some(former)) = (now.get(index), was.get(index)) else {
        return false;
    };
    let is_a_neighbour = if point == former {
        // Одинаковые точки различить нечем: ушла с места хоть одна такая же — под номером может стоять уже другая.
        let mut places = was.iter().zip(now);
        places.any(|(then, current)| then == former && current != former)
    } else {
        was.contains(point)
    };
    now.len() == was.len() && !is_a_neighbour
}

/// Точки по порядку обхода; последняя соединена с первой.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Contour {
    points: Vec<ContourPoint>,
}

essence::essence! {
    struct Contour { points }
}

impl Contour {
    /// Меньше точек не ограничивают никакой площади.
    pub const MIN_POINTS: usize = 3;
    /// Больше не помещается в шейдер вместе с изгибами.
    pub const MAX_POINTS: usize = 128;

    /// `None` — точек слишком мало или много либо их места — не числа.
    pub fn new(points: Vec<ContourPoint>) -> Option<Self> {
        let finite = |point: &ContourPoint| {
            [point.position, point.handle_in, point.handle_out]
                .iter()
                .all(|part| part.is_finite())
        };
        let fits = (Self::MIN_POINTS..=Self::MAX_POINTS).contains(&points.len());
        (fits && points.iter().all(finite)).then_some(Self { points })
    }

    pub fn points(&self) -> &[ContourPoint] {
        &self.points
    }

    /// Та же ли точка стоит под номером `index`, что была в контуре `was`. Сдвинуться она могла, а сосед на её месте — уже другая.
    pub fn keeps_point(&self, was: &Self, index: usize) -> bool {
        keeps_point(&self.points, &was.points, index)
    }

    /// Точка на стороне, которая начинается в `side`; `share` — доля пути по ней.
    pub fn point_on_side(&self, side: usize, share: f32) -> Option<MaskVector> {
        self.split_side(side, share)
            .map(|[_, middle, _]| middle.position)
    }

    /// Ставит точку на сторону `side`. Форма контура при этом не меняется.
    #[must_use]
    pub fn with_point(&self, side: usize, share: f32) -> Option<Self> {
        let [from, middle, to] = self.split_side(side, share)?;
        let mut points = self.points.clone();
        let next = (side + 1) % points.len();
        points[side] = from;
        points[next] = to;
        points.insert(side + 1, middle);
        Self::new(points)
    }

    /// Убирает точку. `None` — такой нет или без неё контур исчезнет.
    #[must_use]
    pub fn without_point(&self, index: usize) -> Option<Self> {
        let mut points = self.points.clone();
        (index < points.len()).then(|| points.remove(index))?;
        Self::new(points)
    }

    /// Заменяет одну точку.
    #[must_use]
    pub fn with_changed_point(&self, index: usize, point: ContourPoint) -> Option<Self> {
        let mut points = self.points.clone();
        *points.get_mut(index)? = point;
        Self::new(points)
    }

    /// Сдвигает контур так, чтобы середина его рамки пришлась на ноль. Отдаёт прежнюю середину.
    #[must_use]
    pub fn centered(&self) -> (Self, MaskVector) {
        let places = || self.points.iter().map(|point| point.position);
        let edge = |pick: fn(f32, f32) -> f32, start: f32| {
            places().fold(MaskVector::new(start, start), |edge, place| {
                MaskVector::new(pick(edge.x, place.x), pick(edge.y, place.y))
            })
        };
        let middle = edge(f32::min, f32::MAX).toward(edge(f32::max, f32::MIN), 0.5);
        if self.points.is_empty() {
            return (self.clone(), MaskVector::ZERO);
        }
        let mut moved = self.clone();
        for point in &mut moved.points {
            point.position = point.position.minus(middle);
        }
        (moved, middle)
    }

    /// Форма на пути к `other`. Число точек у поз одной маски всегда одинаково.
    #[must_use]
    pub(super) fn toward(&self, other: &Self, share: f32) -> Self {
        let pairs = self.points.iter().zip(&other.points);
        Self {
            points: pairs.map(|(from, to)| from.toward(to, share)).collect(),
        }
    }

    fn split_side(&self, side: usize, share: f32) -> Option<[ContourPoint; 3]> {
        let from = *self.points.get(side)?;
        let to = *self.points.get((side + 1) % self.points.len())?;
        Some(split(from, to, share))
    }
}

/// Делит сторону на две той же формы: начало, новая точка, конец.
fn split(mut from: ContourPoint, mut to: ContourPoint, share: f32) -> [ContourPoint; 3] {
    if from.handle_out == MaskVector::ZERO && to.handle_in == MaskVector::ZERO {
        let middle = ContourPoint::corner(from.position.toward(to.position, share));
        return [from, middle, to];
    }
    let stops = [
        from.position,
        from.position.plus(from.handle_out),
        to.position.plus(to.handle_in),
        to.position,
    ];
    let first = [0, 1, 2].map(|index| stops[index].toward(stops[index + 1], share));
    let second = [0, 1].map(|index| first[index].toward(first[index + 1], share));
    let position = second[0].toward(second[1], share);
    from.handle_out = first[0].minus(from.position);
    to.handle_in = first[2].minus(to.position);
    let middle = ContourPoint {
        position,
        handle_in: second[0].minus(position),
        handle_out: second[1].minus(position),
    };
    [from, middle, to]
}

weighs!(Contour {
    heap: [],
    lists: [points],
    plain: [],
    shared: [],
});

#[cfg(test)]
mod tests {
    use super::*;

    fn wave() -> Contour {
        let point = |x, y, bend: f32| ContourPoint {
            position: MaskVector::new(x, y),
            handle_in: MaskVector::new(-bend, 0.0),
            handle_out: MaskVector::new(bend, 0.0),
        };
        Contour::new(vec![
            point(0.0, 0.0, 40.0),
            point(100.0, 60.0, 10.0),
            point(50.0, 200.0, -30.0),
        ])
        .unwrap()
    }

    #[test]
    fn a_new_point_does_not_change_the_shape() {
        let before = wave();
        for side in 0..3 {
            let after = before.with_point(side, 0.3).unwrap();
            assert_eq!(after.points().len(), 4);
            for step in 0..=10 {
                let share = step as f32 / 10.0;
                let whole = before.point_on_side(side, share).unwrap();
                let piece = if share <= 0.3 {
                    after.point_on_side(side, share / 0.3)
                } else {
                    after.point_on_side(side + 1, (share - 0.3) / 0.7)
                };
                assert!(
                    piece.unwrap().minus(whole).length() < 1e-3,
                    "{side} {share}"
                );
            }
        }
    }

    #[test]
    fn a_contour_never_loses_its_area_or_outgrows_the_shader() {
        let triangle = wave();
        assert_eq!(triangle.without_point(0), None);
        assert_eq!(triangle.without_point(9), None);
        assert_eq!(triangle.with_point(9, 0.5), None);
        let mut largest = triangle;
        while let Some(next) = largest.with_point(0, 0.5) {
            largest = next;
        }
        assert_eq!(largest.points().len(), Contour::MAX_POINTS);
        let broken = ContourPoint::corner(MaskVector::new(f32::NAN, 0.0));
        assert_eq!(Contour::new(vec![broken; 3]), None);
    }

    #[test]
    fn centring_moves_the_middle_to_zero() {
        let (centred, middle) = wave().centered();
        assert_eq!(middle, MaskVector::new(50.0, 100.0));
        assert_eq!(centred.points()[0].position, MaskVector::new(-50.0, -100.0));
        assert_eq!(centred.centered().1, MaskVector::ZERO);
    }
}
