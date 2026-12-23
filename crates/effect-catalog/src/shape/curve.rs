//! Плавная кривая через точки: сколько отдать на выходе при таком входе.
use super::{mix, mix_all};

/// Точки слева направо, вход от нуля до единицы.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    points: Vec<[f32; 2]>,
    ends: CurveEnds,
}

/// Что происходит у краёв кривой.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveEnds {
    /// До первой точки и после последней кривая ровная.
    Open,
    /// Правый край продолжается левым: так по кругу идут оттенки.
    Joined,
}

impl Curve {
    /// Больше точек руками не ставят, а ход между двумя разными кривыми их складывает.
    pub const MOST_POINTS: usize = 32;

    /// `None` — точек меньше двух или слишком много, они не по порядку либо это не числа.
    pub fn new(points: Vec<[f32; 2]>) -> Option<Self> {
        Self::with_ends(points, CurveEnds::Open)
    }

    /// Точки те же, края другие. У замкнутой кривой единица — это снова ноль, поэтому точки
    /// на единице у неё нет.
    pub fn with_ends(points: Vec<[f32; 2]>, ends: CurveEnds) -> Option<Self> {
        let is_known = |[x, y]: &[f32; 2]| (0.0..=1.0).contains(x) && y.is_finite();
        let is_fitting = (2..=Self::MOST_POINTS).contains(&points.len())
            && points.iter().all(is_known)
            && points.is_sorted_by(|left, right| left[0] < right[0])
            && (ends == CurveEnds::Open || points.iter().all(|point| point[0] < 1.0));
        is_fitting.then_some(Self { points, ends })
    }

    /// Выход равен входу.
    pub(crate) fn even() -> Self {
        Self {
            points: vec![[0.0, 0.0], [1.0, 1.0]],
            ends: CurveEnds::Open,
        }
    }

    /// Прямая от `start` до `end`.
    pub(crate) fn straight(start: f32, end: f32) -> Option<Self> {
        Self::new(vec![[0.0, start], [1.0, end]])
    }

    pub fn points(&self) -> &[[f32; 2]] {
        &self.points
    }

    pub const fn ends(&self) -> CurveEnds {
        self.ends
    }

    /// Та же кривая с другими точками. `None` — такой кривой не бывает.
    pub fn with_points(&self, points: Vec<[f32; 2]>) -> Option<Self> {
        Self::with_ends(points, self.ends)
    }

    /// Та же кривая с другими высотами точек.
    pub(crate) fn with_heights(mut self, change: impl Fn(f32) -> f32) -> Self {
        for [_, y] in &mut self.points {
            *y = change(*y);
        }
        self
    }

    /// Высота кривой. Между точками она не выходит за их высоты: лишних волн не бывает.
    pub fn value_at(&self, x: f32) -> f32 {
        let x = match self.ends {
            CurveEnds::Open => x,
            CurveEnds::Joined => x.rem_euclid(1.0),
        };
        let next = self.points.partition_point(|point| point[0] <= x) as isize;
        let left = next - 1;
        let (from, to) = match (self.point(left), self.point(next)) {
            (Some(from), Some(to)) => (from, to),
            (Some(edge), None) | (None, Some(edge)) => return edge[1],
            // Точек не меньше двух, поэтому рядом всегда есть хотя бы одна.
            (None, None) => return 0.0,
        };
        let width = to[0] - from[0];
        let along = (x - from[0]) / width;
        // Кубический отрезок Эрмита по высотам и наклонам концов.
        let (square, cube) = (along * along, along * along * along);
        let rise = to[1] - from[1];
        from[1]
            + rise * (3.0 * square - 2.0 * cube)
            + width * self.slope(left) * (cube - 2.0 * square + along)
            + width * self.slope(next) * (cube - square)
    }

    /// Точка по номеру. У замкнутой кривой за последней снова идёт первая, на круг правее.
    fn point(&self, at: isize) -> Option<[f32; 2]> {
        let count = self.points.len() as isize;
        let turns = match self.ends {
            CurveEnds::Open if !(0..count).contains(&at) => return None,
            CurveEnds::Open => 0,
            CurveEnds::Joined => at.div_euclid(count),
        };
        let [x, y] = self.points[at.rem_euclid(count) as usize];
        Some([x + turns as f32, y])
    }

    /// Наклон в точке. На вершине он нулевой, иначе — среднее гармоническое соседних отрезков:
    /// с ним кривая не перескакивает точку (Фрич и Бутланд).
    fn slope(&self, at: isize) -> f32 {
        let secant = |left: isize| {
            let (from, to) = (self.point(left)?, self.point(left + 1)?);
            Some((to[1] - from[1]) / (to[0] - from[0]))
        };
        let (before, after) = match (secant(at - 1), secant(at)) {
            (Some(before), Some(after)) => (before, after),
            // У края соседний отрезок один.
            (Some(only), None) | (None, Some(only)) => return only,
            (None, None) => return 0.0,
        };
        if before * after <= 0.0 {
            return 0.0;
        }
        2.0 * before * after / (before + after)
    }

    /// Кривая на пути к `next`. Точки идут каждая к своей; если их не поровну, смешиваются высоты.
    pub(crate) fn blended(&self, next: &Self, progress: f32) -> Self {
        if self.points.len() == next.points.len() {
            let pairs = self.points.iter().zip(&next.points);
            let points = pairs.map(|(from, to)| mix_all(*from, *to, progress));
            return self
                .with_points(points.collect())
                .unwrap_or_else(|| self.clone());
        }
        let both = self.points.iter().chain(&next.points);
        let mut places: Vec<f32> = both.map(|point| point[0]).collect();
        places.sort_by(f32::total_cmp);
        places.dedup();
        let height = |x: f32| mix(self.value_at(x), next.value_at(x), progress);
        let points = places.into_iter().map(|x| [x, height(x)]);
        // Точек вышло больше предела — кривая ждёт следующего ключа.
        self.with_points(points.collect())
            .unwrap_or_else(|| self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(points: &[[f32; 2]]) -> Curve {
        Curve::new(points.to_vec()).unwrap()
    }

    #[test]
    fn a_curve_goes_through_its_points_without_extra_waves() {
        let points = [[0.1, 0.0], [0.3, 0.8], [0.35, 0.8], [0.9, 0.2]];
        let bent = curve(&points);
        for [x, y] in points {
            assert!((bent.value_at(x) - y).abs() < 1e-6);
        }
        for step in 0..=1000 {
            let height = bent.value_at(step as f32 / 1000.0);
            assert!((-1e-6..=0.8 + 1e-6).contains(&height), "{step}: {height}");
        }
        assert_eq!((bent.value_at(0.0), bent.value_at(1.0)), (0.0, 0.2));
        let straight = Curve::straight(0.0, 1.0).unwrap();
        for x in [0.0, 0.123, 0.5, 0.99, 1.0] {
            assert!((straight.value_at(x) - x).abs() < 1e-6, "{x}");
        }
    }

    #[test]
    fn a_joined_curve_has_no_seam() {
        let points = vec![[0.1, 0.0], [0.4, 0.5], [0.9, -0.5]];
        let around = Curve::with_ends(points.clone(), CurveEnds::Joined).unwrap();
        for [x, y] in points {
            assert!((around.value_at(x) - y).abs() < 1e-6);
            assert!((around.value_at(x + 1.0) - y).abs() < 1e-5);
        }
        assert!((around.value_at(0.0) - around.value_at(1.0)).abs() < 1e-6);
        // Между последней точкой и первой кривая идёт через край, а не стоит на месте.
        let (before, after) = (around.value_at(0.999), around.value_at(0.001));
        assert!(
            (-0.5..0.0).contains(&before) && before < after,
            "{before} {after}"
        );
        assert_eq!(
            Curve::with_ends(vec![[0.0, 0.0], [1.0, 0.0]], CurveEnds::Joined),
            None,
            "единица — это снова ноль"
        );
    }

    #[test]
    fn only_ordered_finite_points_make_a_curve() {
        for points in [
            vec![[0.0, 0.0]],
            vec![[0.5, 0.0], [0.5, 1.0]],
            vec![[0.6, 0.0], [0.5, 1.0]],
            vec![[0.0, f32::NAN], [1.0, 1.0]],
            vec![[-0.1, 0.0], [1.0, 1.0]],
            (0..33).map(|x| [x as f32 / 40.0, 0.0]).collect(),
        ] {
            assert_eq!(Curve::new(points.clone()), None, "{points:?}");
        }
    }

    #[test]
    fn curves_with_a_different_number_of_points_still_flow() {
        let low = curve(&[[0.0, 0.0], [1.0, 0.0]]);
        let high = curve(&[[0.0, 1.0], [0.5, 0.5], [1.0, 1.0]]);
        let half = low.blended(&high, 0.5);
        assert_eq!(half, curve(&[[0.0, 0.5], [0.5, 0.25], [1.0, 0.5]]));
        let moved = curve(&[[0.0, 0.0], [0.2, 1.0]]);
        let other = curve(&[[0.4, 0.0], [0.8, 0.0]]);
        assert_eq!(moved.blended(&other, 0.5), curve(&[[0.2, 0.0], [0.5, 0.5]]));
    }
}
