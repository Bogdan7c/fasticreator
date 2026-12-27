//! Место одной ручкой или двумя: перевод пути в дорожки осей и обратно.
//!
//! Прямой ход с одинаковой плавностью переводится точно. Остальному подбираются кривые: ключей
//! становится чуть больше, а разницы в движении не видно.
use super::{
    Bend, Easing, Keyframe, KeyframeTrack, MotionPath, PathPoint, Repeat,
    fit::{self, INVISIBLE, Samples},
    path_point::Span,
};
use crate::model::{mask::MaskVector, time::Time};

/// Две дорожки осей и то, что стоит на оси без ключей.
pub(super) struct Axes<'a> {
    pub tracks: [Option<&'a KeyframeTrack>; 2],
    pub still: [f32; 2],
}

impl Axes<'_> {
    fn at(&self, at: Time) -> MaskVector {
        let part = |axis: usize| {
            let moved = self.tracks[axis].and_then(|track| track.evaluate(at));
            moved.unwrap_or(self.still[axis])
        };
        MaskVector::new(part(0), part(1))
    }

    /// Повтор, общий для обеих осей. Проходы разной длины одним путём не выразить: он встанет
    /// после последнего ключа.
    fn shared_repeat(&self) -> Option<Repeat> {
        let mut tracks = self.tracks.into_iter().flatten();
        let first = tracks.next()?;
        let is_same = tracks.all(|track| track.cycle() == first.cycle());
        first.repeat().filter(|_| is_same)
    }

    /// Плавность, общая для обеих осей на отрезке, который начинается ключом `at`.
    fn shared_easing(&self, at: Time, next: Time) -> Option<Easing> {
        let mut shared = None;
        for track in self.tracks.into_iter().flatten() {
            let (from, to) = track.segment_at(at)?;
            if (from.at, to.at) != (at, next) || shared.is_some_and(|known| known != from.easing) {
                return None;
            }
            shared = Some(from.easing);
        }
        shared
    }
}

/// Дорожки осей с тем же движением.
pub(super) fn separated(path: &MotionPath) -> [KeyframeTrack; 2] {
    [|place: MaskVector| place.x, |place: MaskVector| place.y].map(|axis| {
        let keys = path.track().keys();
        let value_at = |at| {
            let point: Option<PathPoint> = path.track().evaluate(at);
            axis(point.unwrap_or_default().place())
        };
        let mut numbers = Vec::with_capacity(keys.len());
        for (index, key) in keys.iter().enumerate() {
            let next = keys.get(index + 1);
            let is_exact = key.easing == Easing::Hold
                || next.is_none_or(|next| Span::between(&key.value, &next.value).is_line());
            let pieces = match next {
                Some(next) if !is_exact => fit::pieces(
                    (key.at, next.at),
                    value_at,
                    |samples| fit::easing(samples, INVISIBLE),
                    |_| Easing::default(),
                ),
                _ => vec![(key.at, key.easing)],
            };
            numbers.extend(pieces.into_iter().map(|(at, easing)| Keyframe {
                at,
                value: value_at(at),
                easing,
            }));
        }
        // Времена взяты у готового пути по порядку, а места конечны: отказа не бывает.
        let mut track = KeyframeTrack::from_keys(numbers).unwrap_or_default();
        track.set_repeat(path.track().repeat());
        track
    })
}

/// Кусок пути: стрелки к двум средним точкам от своих концов и ход по нему.
#[derive(Clone, Copy)]
pub(super) struct Arc {
    pub(super) leaving: MaskVector,
    pub(super) arriving: MaskVector,
    pub(super) easing: Easing,
}

impl Arc {
    /// Место на дуге между своими концами, когда прошла доля времени `share`.
    pub(super) fn place(&self, first: MaskVector, last: MaskVector, share: f64) -> MaskVector {
        let from = PathPoint::free(first, MaskVector::ZERO, self.leaving);
        let to = PathPoint::free(last, self.arriving, MaskVector::ZERO);
        Span::between(&from, &to).at_share(self.easing.progress(share) as f32)
    }

    pub(super) fn straight(easing: Easing) -> Self {
        Self {
            leaving: MaskVector::ZERO,
            arriving: MaskVector::ZERO,
            easing,
        }
    }
}

/// Путь с тем же движением.
pub(super) fn joined(axes: &Axes<'_>) -> MotionPath {
    let tracks = axes.tracks.iter().flatten();
    let mut moments: Vec<Time> = tracks
        .flat_map(|track| track.keys())
        .map(|key| key.at)
        .collect();
    moments.sort_by_key(|at| at.ticks());
    moments.dedup();
    let mut arcs = Vec::with_capacity(moments.len());
    for (index, at) in moments.iter().enumerate() {
        let Some(next) = moments.get(index + 1) else {
            arcs.push((*at, Arc::straight(Easing::default())));
            continue;
        };
        if let Some(shared) = axes.shared_easing(*at, *next) {
            arcs.push((*at, Arc::straight(shared)));
            continue;
        }
        arcs.extend(fit::pieces(
            (*at, *next),
            |at| axes.at(at),
            |samples| arc(samples, INVISIBLE),
            |_| Arc::straight(Easing::default()),
        ));
    }
    let mut arriving = MaskVector::ZERO;
    let keys = arcs.into_iter().map(|(at, arc)| {
        let place = axes.at(at);
        let is_corner = arriving == MaskVector::ZERO && arc.leaving == MaskVector::ZERO;
        let value = if is_corner {
            PathPoint::new(place, Bend::Corner)
        } else {
            PathPoint::free(place, arriving, arc.leaving)
        };
        arriving = arc.arriving;
        Keyframe {
            at,
            value,
            easing: arc.easing,
        }
    });
    // Времена упорядочены и не повторяются, места конечны: отказа не бывает.
    let mut track = KeyframeTrack::from_keys(keys.collect()).unwrap_or_default();
    track.set_repeat(axes.shared_repeat());
    MotionPath::new(track)
}

/// Одна дуга, которая проходит образцы вовремя, с точностью `tolerance`. `None` — не хватает.
pub(super) fn arc(samples: &Samples<MaskVector>, tolerance: f32) -> Option<Arc> {
    let [across, down] = [|place: &MaskVector| place.x, |place: &MaskVector| place.y]
        .map(|axis| fit::middle_points(&samples.each_ref().map(axis)));
    let (first, last) = (samples[0], samples[samples.len() - 1]);
    let leaving = MaskVector::new(across[0], down[0]).minus(first);
    let arriving = MaskVector::new(across[1], down[1]).minus(last);
    let from = PathPoint::free(first, MaskVector::ZERO, leaving);
    let to = PathPoint::free(last, arriving, MaskVector::ZERO);
    let span = Span::between(&from, &to);
    let length = span.length();
    if length <= tolerance {
        let is_still = |place: &MaskVector| place.minus(first).length() <= tolerance * 2.0;
        let rest = Arc::straight(Easing::default());
        return samples.iter().all(is_still).then_some(rest);
    }
    // Скорость у пути своя — доля пройденной длины. Точки кривой стоят на ней по времени.
    let mut passed = 0.0;
    let mut before = first;
    let lengths = std::array::from_fn(|step| {
        let place = span.at(fit::share_of(step));
        passed += place.minus(before).length();
        before = place;
        passed
    });
    // Хорды короче дуги, поэтому доля берётся от их же суммы.
    let easing = fit::easing(&lengths.map(|way: f32| way * length / passed), tolerance)?;
    let is_near = samples.iter().enumerate().all(|(step, place)| {
        let share = easing.progress(f64::from(fit::share_of(step))) as f32;
        span.at_share(share).minus(*place).length() <= tolerance * 2.0
    });
    is_near.then_some(Arc {
        leaving,
        arriving,
        easing,
    })
}
