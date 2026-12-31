//! Миги, в которые рисуют монтаж, и время, которое в эти миги нужно.
//!
//! По этим правилам рисуют вложенный монтаж и открывают затвор. По ним же заранее судят, хватит ли рисованию физики: второго счёта быть не
//! должно, иначе предсказание и картинка разойдутся.
use super::{MediaSegment, Timeline, VisualClip};
use crate::time::{MediaRange, MediaTime};
use std::ops::Range;

/// Миг, в который рисуют монтаж.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shot {
    pub(crate) at: MediaTime,
    /// Сколько времени этого монтажа проходит за один показанный кадр.
    pub(crate) frame: MediaTime,
}

impl VisualClip {
    /// Миг монтажа `inner`, который клип показывает куском `segment`, пока снаружи идёт `shot`.
    pub(crate) fn shot_inside(&self, segment: &MediaSegment, shot: Shot, inner: &Timeline) -> Shot {
        let offset = shot.at.saturating_sub(self.range.start);
        let is_within = self.range.contains(shot.at);
        Shot {
            at: inner.shown_moment(segment.source_time(offset), is_within),
            frame: segment.frame_inside(offset, shot.frame, inner.frame_rate.frame_start(1)),
        }
    }

    /// Время, из которого складывается картинка клипа: пока открыт затвор, а без смаза — один миг.
    pub(crate) fn exposed(&self, shot: Shot) -> MediaRange {
        let open = self.open_shutter(shot.at, shot.frame);
        open.unwrap_or_else(|| one_moment(shot.at))
    }
}

pub(super) const fn one_moment(at: MediaTime) -> MediaRange {
    MediaRange::new(at, at.saturating_add(MediaTime::from_ticks(1)))
}

/// Миги одного монтажа по порядку, хотя бы один. Время в них идёт в одну сторону или стоит, поэтому нужные ищут делением пополам, а не
/// перебором.
pub(super) struct Shots<'a> {
    numbers: Range<i64>,
    shot: &'a dyn Fn(i64) -> Shot,
}

impl<'a> Shots<'a> {
    /// `None` — мигов нет.
    pub(super) fn of(numbers: Range<i64>, shot: &'a dyn Fn(i64) -> Shot) -> Option<Self> {
        (!numbers.is_empty()).then_some(Self { numbers, shot })
    }

    /// Те, что попали в `span`.
    pub(super) fn within(&self, span: MediaRange) -> Option<Self> {
        let [first, last] = self.ends();
        let numbers = if first.at <= last.at {
            self.first_where(|at| at >= span.start)..self.first_where(|at| at >= span.end)
        } else {
            self.first_where(|at| at < span.end)..self.first_where(|at| at < span.start)
        };
        Self::of(numbers, self.shot)
    }

    /// Эти же миги, но увиденные монтажом, который `clip` показывает куском `segment`.
    pub(super) fn each_inside(
        &self,
        clip: &VisualClip,
        (segment, inner): (&MediaSegment, &Timeline),
        visit: &mut dyn FnMut(&Shots<'_>),
    ) {
        // За своими краями клип стоит на крайнем кадре, и ход времени внутри него там ломается.
        let sides = [
            MediaRange::new(MediaTime::from_ticks(i64::MIN), clip.range.start),
            clip.range,
            MediaRange::new(clip.range.end, MediaTime::MAX),
        ];
        for own in sides.into_iter().filter_map(|side| self.within(side)) {
            let inside = |number| clip.shot_inside(segment, (own.shot)(number), inner);
            if let Some(shots) = Shots::of(own.numbers.clone(), &inside) {
                visit(&shots);
            }
        }
    }

    pub(super) fn ends(&self) -> [Shot; 2] {
        [self.numbers.start, self.numbers.end - 1].map(self.shot)
    }

    /// От самого раннего мига до самого позднего.
    pub(super) fn span(&self) -> MediaRange {
        let [first, last] = self.ends().map(|shot| one_moment(shot.at));
        first.joined_with(last)
    }

    /// Номер первого мига, для которого `is_so`. До него нет таких, а после — все такие.
    fn first_where(&self, is_so: impl Fn(MediaTime) -> bool) -> i64 {
        let Range { mut start, mut end } = self.numbers;
        while start < end {
            let middle = start + (end - start) / 2;
            if is_so((self.shot)(middle).at) {
                end = middle;
            } else {
                start = middle + 1;
            }
        }
        start
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{range, seconds};

    fn shot(at: f64) -> Shot {
        Shot {
            at: seconds(at),
            frame: seconds(0.1),
        }
    }

    /// Вперёд, назад и на месте: находят те же миги, что и перебором.
    #[test]
    fn shots_within_a_span_are_found_in_any_direction() {
        let ways: [fn(i64) -> f64; 3] = [
            |number| number as f64 * 0.3,
            |number| 9.0 - number as f64 * 0.7,
            |_| 2.5,
        ];
        for way in ways {
            let place = |number| shot(way(number));
            let shots = Shots::of(0..12, &place).unwrap();
            for (start, end) in [(0.0, 9.5), (1.0, 2.5), (2.5, 2.6), (3.05, 3.1), (-2.0, 0.0)] {
                let span = range(start, end);
                let expected: Vec<_> = (0..12)
                    .filter(|own| span.contains(place(*own).at))
                    .collect();
                let found = shots.within(span).map_or(0..0, |own| own.numbers);
                assert_eq!(found.collect::<Vec<_>>(), expected, "{start}..{end}");
            }
        }
        assert!(Shots::of(3..3, &shot_at_zero).is_none());
    }

    fn shot_at_zero(_: i64) -> Shot {
        shot(0.0)
    }
}
