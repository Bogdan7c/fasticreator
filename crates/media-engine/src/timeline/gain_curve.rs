//! Кривая громкости: её рисует автоматика, а не рука.
use crate::time::MediaTime;
use std::sync::Arc;

/// Громкость в один момент. Между точками она идёт по прямой в децибелах.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GainPoint {
    pub at: MediaTime,
    pub db: f32,
}

/// Во времени того, кому она принадлежит. До первой точки и после последней громкость стоит.
/// Копии делят одни и те же точки.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GainCurve(Arc<[GainPoint]>);

impl GainCurve {
    /// Точки расставляются по времени; не числа отбрасываются.
    pub fn new(mut points: Vec<GainPoint>) -> Self {
        points.retain(|point| point.db.is_finite());
        points.sort_by_key(|point| point.at);
        Self(points.into())
    }

    pub fn points(&self) -> &[GainPoint] {
        &self.0
    }

    /// Не меняет звук нигде.
    pub fn is_flat(&self) -> bool {
        self.0.iter().all(|point| point.db == 0.0)
    }

    pub fn db_at(&self, at: MediaTime) -> f32 {
        let next = self.0.partition_point(|point| point.at <= at);
        let before = next.checked_sub(1).map(|index| self.0[index]);
        match (before, self.0.get(next)) {
            (None, None) => 0.0,
            (Some(only), None) => only.db,
            (None, Some(only)) => only.db,
            (Some(from), Some(to)) => {
                let length = to.at.saturating_sub(from.at).as_secs_f64();
                let passed = at.saturating_sub(from.at).as_secs_f64();
                from.db + (to.db - from.db) * (passed / length) as f32
            }
        }
    }

    /// Множитель громкости.
    pub fn gain_at(&self, at: MediaTime) -> f32 {
        10f32.powf(self.db_at(at) / 20.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: f64) -> MediaTime {
        MediaTime::from_secs_f64(seconds)
    }

    fn point(seconds: f64, db: f32) -> GainPoint {
        GainPoint {
            at: at(seconds),
            db,
        }
    }

    #[test]
    fn volume_goes_straight_between_points_and_stands_outside() {
        let curve = GainCurve::new(vec![
            point(2.0, -12.0),
            point(1.0, 0.0),
            point(3.0, f32::NAN),
        ]);
        let heard = [0.0, 1.0, 1.5, 2.0, 9.0].map(|seconds| curve.db_at(at(seconds)));
        assert_eq!(heard, [0.0, 0.0, -6.0, -12.0, -12.0]);
        assert!(!curve.is_flat());
        assert!((curve.gain_at(at(5.0)) - 0.2512).abs() < 1e-3);
    }

    #[test]
    fn an_empty_curve_changes_nothing() {
        let curve = GainCurve::default();
        assert!(curve.is_flat());
        assert_eq!(curve.gain_at(at(1.0)), 1.0);
    }

    #[test]
    fn points_of_one_moment_make_a_step() {
        let curve = GainCurve::new(vec![point(1.0, 0.0), point(1.0, -6.0)]);
        assert_eq!(curve.db_at(at(0.999)), 0.0);
        assert_eq!(curve.db_at(at(1.0)), -6.0);
    }
}
