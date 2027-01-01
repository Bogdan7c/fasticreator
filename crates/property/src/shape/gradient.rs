//! Переход цветов: цвет в каждой точке отрезка от нуля до единицы.
use super::{mix, mix_all};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    /// Место от нуля до единицы.
    pub at: f32,
    /// Цвет, каким его видно на экране, и непрозрачность.
    pub color: [f32; 4],
}

essence::essence! {
    struct GradientStop { at, color }
}

/// Цвета слева направо. Два на одном месте дают резкую границу.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    stops: Vec<GradientStop>,
}

essence::essence! {
    struct Gradient { stops }
}

impl Gradient {
    pub const MOST_STOPS: usize = 16;

    /// `None` — цветов меньше двух или слишком много, они не по порядку либо это не числа.
    pub fn new(stops: Vec<GradientStop>) -> Option<Self> {
        let is_known = |stop: &GradientStop| {
            (0.0..=1.0).contains(&stop.at) && stop.color.iter().all(|part| part.is_finite())
        };
        let is_fitting = (2..=Self::MOST_STOPS).contains(&stops.len())
            && stops.iter().all(is_known)
            && stops.is_sorted_by(|left, right| left.at <= right.at);
        is_fitting.then_some(Self { stops })
    }

    pub fn stops(&self) -> &[GradientStop] {
        &self.stops
    }

    pub(crate) fn with_colors(mut self, change: impl Fn([f32; 4]) -> [f32; 4]) -> Self {
        for stop in &mut self.stops {
            stop.color = change(stop.color);
        }
        self
    }

    /// Цвет в точке. На резкой границе — тот, что справа.
    pub fn color_at(&self, at: f32) -> [f32; 4] {
        self.between(self.stops.partition_point(|stop| stop.at <= at), at)
    }

    /// Цвет подходит к точке слева.
    fn color_before(&self, at: f32) -> [f32; 4] {
        self.between(self.stops.partition_point(|stop| stop.at < at), at)
    }

    /// Цвет в точке `at`, справа от которой стоит `next`.
    fn between(&self, next: usize, at: f32) -> [f32; 4] {
        let left = next.checked_sub(1).map(|left| self.stops[left]);
        match (left, self.stops.get(next)) {
            (Some(left), Some(right)) => {
                let along = (at - left.at) / (right.at - left.at);
                mix_all(left.color, right.color, along)
            }
            (Some(edge), None) => edge.color,
            (None, _) => self.stops[0].color,
        }
    }

    /// Переход на пути к `next`. Цвета идут каждый к своему; если их не поровну, смешиваются сами
    /// картинки переходов.
    pub(crate) fn blended(&self, next: &Self, progress: f32) -> Self {
        let stops: Vec<GradientStop> = if self.stops.len() == next.stops.len() {
            let pairs = self.stops.iter().zip(&next.stops);
            let between = pairs.map(|(from, to)| GradientStop {
                at: mix(from.at, to.at, progress),
                color: mix_all(from.color, to.color, progress),
            });
            between.collect()
        } else {
            let both = self.stops.iter().chain(&next.stops);
            let mut places: Vec<f32> = both.map(|stop| stop.at).collect();
            places.sort_by(f32::total_cmp);
            places.dedup();
            let sides = places.into_iter().flat_map(|at| {
                let left = mix_all(self.color_before(at), next.color_before(at), progress);
                let right = mix_all(self.color_at(at), next.color_at(at), progress);
                let edge = (left != right).then_some(GradientStop { at, color: left });
                edge.into_iter().chain([GradientStop { at, color: right }])
            });
            sides.collect()
        };
        // Цветов вышло больше предела — переход ждёт следующего ключа.
        Self::new(stops).unwrap_or_else(|| self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(at: f32, level: f32) -> GradientStop {
        GradientStop {
            at,
            color: [level, level, level, 1.0],
        }
    }

    fn gradient(stops: &[GradientStop]) -> Gradient {
        Gradient::new(stops.to_vec()).unwrap()
    }

    #[test]
    fn colours_flow_between_stops_and_break_where_two_meet() {
        let edge = gradient(&[gray(0.2, 0.0), gray(0.6, 0.4), gray(0.6, 1.0)]);
        let level = |at| edge.color_at(at)[0];
        assert_eq!((level(0.0), level(0.2), level(1.0)), (0.0, 0.0, 1.0));
        assert!((level(0.4) - 0.2).abs() < 1e-6);
        assert!((edge.color_before(0.6)[0] - 0.4).abs() < 1e-6);
        assert_eq!(level(0.6), 1.0);
    }

    #[test]
    fn only_ordered_finite_stops_make_a_gradient() {
        for stops in [
            vec![gray(0.0, 0.0)],
            vec![gray(0.6, 0.0), gray(0.5, 0.0)],
            vec![gray(0.0, f32::INFINITY), gray(0.5, 0.0)],
            vec![gray(0.0, 0.0), gray(1.5, 0.0)],
            vec![gray(0.5, 0.0); 17],
        ] {
            assert_eq!(Gradient::new(stops.clone()), None, "{stops:?}");
        }
    }

    #[test]
    fn gradients_with_a_different_number_of_stops_still_flow() {
        let dark = gradient(&[gray(0.0, 0.0), gray(1.0, 0.0)]);
        let edge = gradient(&[
            gray(0.0, 0.0),
            gray(0.5, 0.0),
            gray(0.5, 1.0),
            gray(1.0, 1.0),
        ]);
        let half = dark.blended(&edge, 0.5);
        assert_eq!(half.color_at(0.49)[0], 0.0);
        assert_eq!(half.color_at(0.5)[0], 0.5, "граница осталась резкой");
        assert_eq!(half.stops().len(), 4);
    }
}
