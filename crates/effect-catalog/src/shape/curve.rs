//! Плавная кривая через точки: сколько отдать на выходе при таком входе.
use super::{mix, mix_all};

/// Точки слева направо, вход от нуля до единицы. До первой и после последней кривая ровная.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    points: Vec<[f32; 2]>,
}

impl Curve {
    /// Больше точек руками не ставят, а ход между двумя разными кривыми их складывает.
    pub const MOST_POINTS: usize = 32;

    /// `None` — точек меньше двух или слишком много, они не по порядку либо это не числа.
    pub fn new(points: Vec<[f32; 2]>) -> Option<Self> {
        let is_known = |[x, y]: &[f32; 2]| (0.0..=1.0).contains(x) && y.is_finite();
        let is_fitting = (2..=Self::MOST_POINTS).contains(&points.len())
            && points.iter().all(is_known)
            && points.is_sorted_by(|left, right| left[0] < right[0]);
        is_fitting.then_some(Self { points })
    }

    /// Выход равен входу.
    pub(crate) fn even() -> Self {
        Self {
            points: vec![[0.0, 0.0], [1.0, 1.0]],
        }
    }

    /// Прямая от `start` до `end`.
    pub(crate) fn straight(start: f32, end: f32) -> Option<Self> {
        Self::new(vec![[0.0, start], [1.0, end]])
    }

    pub fn points(&self) -> &[[f32; 2]] {
        &self.points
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
        let next = self.points.partition_point(|point| point[0] <= x);
        let Some(left) = next.checked_sub(1) else {
            return self.points[0][1];
        };
        let (from, Some(to)) = (self.points[left], self.points.get(next)) else {
            return self.points[left][1];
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

    /// Наклон в точке. На вершине он нулевой, иначе — среднее гармоническое соседних отрезков:
    /// с ним кривая не перескакивает точку (Фрич и Бутланд).
    fn slope(&self, at: usize) -> f32 {
        let secant = |left: usize| {
            let (from, to) = (self.points[left], self.points[left + 1]);
            (to[1] - from[1]) / (to[0] - from[0])
        };
        if at == 0 {
            return secant(0);
        }
        if at + 1 == self.points.len() {
            return secant(at - 1);
        }
        let (before, after) = (secant(at - 1), secant(at));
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
            return Self::new(points.collect()).unwrap_or_else(|| self.clone());
        }
        let both = self.points.iter().chain(&next.points);
        let mut places: Vec<f32> = both.map(|point| point[0]).collect();
        places.sort_by(f32::total_cmp);
        places.dedup();
        let height = |x: f32| mix(self.value_at(x), next.value_at(x), progress);
        let points = places.into_iter().map(|x| [x, height(x)]);
        // Точек вышло больше предела — кривая ждёт следующего ключа.
        Self::new(points.collect()).unwrap_or_else(|| self.clone())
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
