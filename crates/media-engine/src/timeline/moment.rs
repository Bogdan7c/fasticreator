//! Момент, в который спрашивают вид клипа.
//!
//! Внутри составного клипа времени два: своё, которое бывает замедлено, развёрнуто или стоит, и
//! время снаружи. Ручка, вынесенная наружу, живёт по наружному: содержимое может ждать на одном
//! кадре, а её ключи в это время идут.
use crate::time::MediaTime;

/// Монтаж, внутри которого лежит тот, что рисуется.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    /// Его показанный момент.
    pub at: MediaTime,
    /// Сколько его времени проходит за один показанный кадр.
    pub frame: MediaTime,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment<'a> {
    /// Время того монтажа, в котором лежит клип.
    pub at: MediaTime,
    /// На какую долю кадра этот момент отстоит от показанного: смаз собирают из соседних.
    drift: f64,
    /// Монтажи снаружи, начиная с самого внешнего.
    above: &'a [Level],
}

impl<'a> Moment<'a> {
    /// Момент внутри монтажей `above`. `drift` — доля кадра от показанного момента.
    pub const fn inside(at: MediaTime, above: &'a [Level], drift: f64) -> Self {
        Self { at, drift, above }
    }

    /// Тот же миг по часам монтажа, на котором лежит составной клип. `None` — снаружи ничего нет.
    pub fn outside(self) -> Option<Self> {
        let (level, above) = self.above.split_last()?;
        let passed =
            MediaTime::from_ticks((level.frame.ticks() as f64 * self.drift).round() as i64);
        Some(Self {
            at: level.at.saturating_add(passed),
            drift: self.drift,
            above,
        })
    }
}

impl From<MediaTime> for Moment<'static> {
    /// Показанный момент монтажа, который ни во что не вложен.
    fn from(at: MediaTime) -> Self {
        Self::inside(at, &[], 0.0)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const fn ticks(count: i64) -> MediaTime {
        MediaTime::from_ticks(count)
    }

    #[test]
    fn every_montage_outside_has_its_own_clock() {
        let above = [
            Level {
                at: ticks(1_000),
                frame: ticks(100),
            },
            Level {
                at: ticks(50),
                frame: ticks(40),
            },
        ];
        let shown = Moment::inside(ticks(7), &above, 0.0);
        let parent = shown.outside().unwrap();
        assert_eq!(parent.at, ticks(50));
        assert_eq!(parent.outside().unwrap().at, ticks(1_000));
        assert_eq!(parent.outside().unwrap().outside(), None);
        // Четверть кадра назад — это четверть кадра у каждого монтажа, а кадры у них разной длины.
        let earlier = Moment::inside(ticks(7), &above, -0.25).outside().unwrap();
        assert_eq!(earlier.at, ticks(40));
        assert_eq!(earlier.outside().unwrap().at, ticks(975));
        assert_eq!(Moment::from(ticks(7)).outside(), None);
    }
}
