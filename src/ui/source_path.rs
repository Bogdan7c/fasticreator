//! Какой момент материала изображает каждая точка клипа.
use crate::model::{
    project::{Clip, ClipMotion},
    time::Time,
};

/// Точка излома: доля ширины клипа и секунда материала под ней.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Knot {
    share: f64,
    source: f64,
}

/// Путь по материалу слева направо, из прямых отрезков. У обратного хода материал убывает.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SourcePath {
    /// Не меньше двух; доли не убывают.
    knots: Vec<Knot>,
}

impl SourcePath {
    /// Материал идёт с одной скоростью.
    pub(super) fn straight(start: f64, end: f64) -> Self {
        let knot = |share, source| Knot { share, source };
        Self {
            knots: vec![knot(0.0, start), knot(1.0, end)],
        }
    }

    pub(super) fn of_clip(clip: &Clip) -> Self {
        let seen = |at: Time| clip.source_time_at(at).as_secs_f64();
        let mut path = Self::straight(seen(clip.start()), seen(clip.end()));
        // Одна скорость на весь клип — прямая: лишний раз отрезки не собираем.
        if clip.speed().constant().is_none() && clip.motion() != ClipMotion::Hold {
            let whole = clip.duration().ticks() as f64;
            let inner = clip.stretches().into_iter().filter_map(|stretch| {
                let share = stretch.offset.ticks() as f64 / whole;
                (share > 0.0 && share < 1.0).then_some(Knot {
                    share,
                    source: stretch.source.as_secs_f64(),
                })
            });
            path.knots.splice(1..1, inner);
        }
        path
    }

    /// Весь клип показывает один момент.
    pub(super) fn is_still(&self) -> bool {
        self.knots.first().map(|knot| knot.source) == self.knots.last().map(|knot| knot.source)
    }

    /// Секунда материала в этой доле ширины. За краями продолжаются крайние отрезки.
    pub(super) fn at(&self, share: f64) -> f64 {
        let next = self.knots.partition_point(|knot| knot.share <= share);
        self.along(next, |knot| knot.share, |knot| knot.source, share)
    }

    /// Доля ширины, в которой виден этот момент материала.
    fn share_of(&self, source: f64) -> f64 {
        let forward = !self.goes_back();
        let passed = |knot: &Knot| (knot.source <= source) == forward || knot.source == source;
        let next = self.knots.partition_point(passed);
        self.along(next, |knot| knot.source, |knot| knot.share, source)
    }

    fn goes_back(&self) -> bool {
        self.knots.last().map(|knot| knot.source) < self.knots.first().map(|knot| knot.source)
    }

    /// Прямая через отрезок, который кончается точкой `next`.
    fn along(
        &self,
        next: usize,
        from: impl Fn(&Knot) -> f64,
        to: impl Fn(&Knot) -> f64,
        value: f64,
    ) -> f64 {
        let next = next.clamp(1, self.knots.len() - 1);
        let (left, right) = (&self.knots[next - 1], &self.knots[next]);
        let width = from(right) - from(left);
        if width == 0.0 {
            return to(left);
        }
        to(left) + (value - from(left)) / width * (to(right) - to(left))
    }

    /// Клип внутри составного: доли ширины, между которыми он виден, и его собственный путь.
    pub(super) fn through(&self, inner: &Clip) -> (f64, f64, Self) {
        let edges = [inner.start(), inner.end()].map(|at| self.share_of(at.as_secs_f64()));
        // У обратного хода снаружи начало клипа оказывается справа.
        let (left, right) = (edges[0].min(edges[1]), edges[0].max(edges[1]));
        let own = Self::of_clip(inner);
        let length = inner.duration().as_secs_f64();
        let start = inner.start().as_secs_f64();
        let mut shares: Vec<f64> = self.knots.iter().map(|knot| knot.share).collect();
        shares.extend(
            own.knots
                .iter()
                .map(|knot| self.share_of(start + knot.share * length)),
        );
        shares.retain(|share| *share > left && *share < right);
        shares.sort_by(f64::total_cmp);
        shares.insert(0, left);
        shares.push(right);
        let width = (right - left).max(f64::MIN_POSITIVE);
        let knots = shares.into_iter().map(|share| Knot {
            share: (share - left) / width,
            source: own.at((self.at(share) - start) / length),
        });
        let path = Self {
            knots: knots.collect(),
        };
        (left, right, path)
    }
}

#[cfg(test)]
#[path = "source_path_tests.rs"]
mod tests;
