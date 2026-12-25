//! Путь пера: точки, которые поставили рукой. Точки те же, что у контура маски, но путь бывает и
//! незамкнутым, а пределов шейдера у него нет: его рисуют по краям.
use super::look::{course_of, point_of};
use crate::model::mask::{ContourPoint, MaskVector};
use figures::{Knot, Track};

#[derive(Debug, Clone, PartialEq)]
pub struct PenPath {
    /// Места — от середины клипа.
    points: Vec<ContourPoint>,
}

impl PenPath {
    /// Из одной точки линии не выйдет.
    pub const LEAST_POINTS: usize = 2;
    /// Предел бережёт видеокарту и файл проекта; рукой столько не поставить.
    pub const MOST_POINTS: usize = 2000;

    /// `None` — точек слишком мало или много либо их места — не числа.
    pub fn new(points: Vec<ContourPoint>) -> Option<Self> {
        let is_sound = |point: &ContourPoint| {
            let parts = [point.position, point.handle_in, point.handle_out];
            parts.iter().all(|part| part.is_finite())
        };
        let fits = (Self::LEAST_POINTS..=Self::MOST_POINTS).contains(&points.len());
        (fits && points.iter().all(is_sound)).then_some(Self { points })
    }

    pub fn points(&self) -> &[ContourPoint] {
        &self.points
    }

    /// Плавная волна: такой путь кладут плиткой, а не ведут пером.
    pub(super) fn usual() -> Self {
        let point = |x: f32, y: f32, reach: MaskVector| ContourPoint {
            position: MaskVector::new(x, y),
            handle_in: reach.times(-1.0),
            handle_out: reach,
        };
        Self {
            points: vec![
                point(-240.0, 60.0, MaskVector::new(60.0, -100.0)),
                point(0.0, 0.0, MaskVector::new(80.0, 60.0)),
                point(240.0, -60.0, MaskVector::new(50.0, -100.0)),
            ],
        }
    }

    pub(super) fn track(&self, is_closed: bool) -> Track {
        let knots = self.points.iter().map(|point| Knot {
            at: point_of(point.position),
            before: point_of(point.handle_in),
            after: point_of(point.handle_out),
        });
        Track {
            knots: knots.collect(),
            is_closed,
        }
    }

    /// Путь ломаной: так его рисуют поверх кадра.
    pub fn course(&self, is_closed: bool, flatness: f64) -> Vec<MaskVector> {
        course_of(&self.track(is_closed), flatness)
    }

    /// Заменяет точку. `None` — такой нет.
    #[must_use]
    pub fn with_changed_point(&self, index: usize, point: ContourPoint) -> Option<Self> {
        let mut points = self.points.clone();
        *points.get_mut(index)? = point;
        Self::new(points)
    }

    /// Убирает точку. `None` — такой нет или без неё пути не останется.
    #[must_use]
    pub fn without_point(&self, index: usize) -> Option<Self> {
        let mut points = self.points.clone();
        (index < points.len()).then(|| points.remove(index))?;
        Self::new(points)
    }

    /// Ставит точку на сторону, которая начинается в `side`; линия при этом не меняется. Последняя
    /// сторона есть только у замкнутого пути.
    #[must_use]
    pub fn with_point_on_side(&self, side: usize, share: f32) -> Option<Self> {
        let next = (side + 1) % self.points.len();
        let (from, to) = (self.points.get(side)?, self.points[next]);
        let [from, middle, to] = from.split_toward(to, share);
        let mut points = self.points.clone();
        points[side] = from;
        points[next] = to;
        points.insert(side + 1, middle);
        Self::new(points)
    }

    /// Тот же путь, каждое место которого переставлено: `place` для точек, а усы растут в `grown` раз.
    #[must_use]
    pub fn placed(&self, place: impl Fn(MaskVector) -> MaskVector, grown: MaskVector) -> Self {
        let whisker = |it: MaskVector| MaskVector::new(it.x * grown.x, it.y * grown.y);
        let points = self.points.iter().map(|point| ContourPoint {
            position: place(point.position),
            handle_in: whisker(point.handle_in),
            handle_out: whisker(point.handle_out),
        });
        Self {
            points: points.collect(),
        }
    }
}
