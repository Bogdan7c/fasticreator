//! Музыкальное время: доли, карта темпа и размера, привязка к долям или ко времени.
//!
//! Темп хранится длиной четверти в целых долях тика, поэтому участки складываются точно: сколько бы раз
//! темп ни менялся, ошибка не копится. Округляется только само число ударов в минуту, один раз при вводе.
use crate::time::{Lattice, ProjectTime, TICKS_PER_SECOND, divide_up, to_i64};
use thiserror::Error;

/// Мест в одной четверти. Делится на обычные доли, триоли, квинтоли и септоли до 1/256 без остатка.
/// Не настройка: в этих местах записываются ноты.
pub const BEAT_PLACES: i64 = 1_209_600;
/// Долей тика в длине четверти: ошибка темпа меньше одной тысячемиллиардной.
const TEMPO_FRACTION: i128 = 1 << 16;
/// Знаменатель, общий для всех участков карты.
const SHARED: i128 = BEAT_PLACES as i128 * TEMPO_FRACTION;

/// Музыкальное место от начала карты; четверть — [`BEAT_PLACES`] мест.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Beat(i64);

essence::essence! { struct Beat(own) }

impl Beat {
    pub const ZERO: Self = Self(0);

    pub const fn from_places(places: i64) -> Self {
        Self(places)
    }

    /// Четверть номер `quarter` и доля `numerator / denominator` после неё. Лишнее отбрасывается.
    pub const fn new(quarter: i64, numerator: i64, denominator: i64) -> Self {
        let inside = if denominator == 0 {
            0
        } else {
            BEAT_PLACES * numerator / denominator
        };
        Self(quarter * BEAT_PLACES + inside)
    }

    pub const fn places(self) -> i64 {
        self.0
    }

    /// Место через столько долей после этого.
    #[must_use]
    pub const fn plus(self, length: Self) -> Self {
        Self(self.0 + length.0)
    }
}

/// Темп: сколько длится четверть.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tempo(i128);

impl Tempo {
    /// Медленнее и быстрее музыки не бывает, а дальше тик стал бы крупнее музыкального места.
    pub const SLOWEST: f64 = 1.0;
    pub const FASTEST: f64 = 999.0;

    /// Четвертей в минуту. `None` — не число или за пределами.
    pub fn from_bpm(bpm: f64) -> Option<Self> {
        if !(Self::SLOWEST..=Self::FASTEST).contains(&bpm) {
            return None;
        }
        let minute = 60.0 * TICKS_PER_SECOND as f64 * TEMPO_FRACTION as f64;
        Some(Self((minute / bpm).round() as i128))
    }

    pub fn bpm(self) -> f64 {
        60.0 * TICKS_PER_SECOND as f64 * TEMPO_FRACTION as f64 / self.0 as f64
    }
}

/// Размер такта: `beats` долей по одной `unit`-й.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meter {
    beats: u8,
    unit: u8,
}

impl Meter {
    pub const COMMON: Self = Self { beats: 4, unit: 4 };
    /// Доли, которыми пишут размер. Не настройка: другие доли ноты не имеют.
    pub const UNITS: [u8; 7] = [1, 2, 4, 8, 16, 32, 64];

    /// `None` — такого размера не пишут: доля бывает целой, половинной, четвертной и так до 1/64.
    pub fn new(beats: u8, unit: u8) -> Option<Self> {
        let is_written = beats > 0 && Self::UNITS.contains(&unit);
        is_written.then_some(Self { beats, unit })
    }

    /// Сколько долей в такте.
    pub const fn beats(self) -> u8 {
        self.beats
    }

    /// Какая это доля: 4 — четверть, 8 — восьмая.
    pub const fn unit(self) -> u8 {
        self.unit
    }

    /// Мест в одной доле такта.
    const fn beat_length(self) -> i64 {
        BEAT_PLACES * 4 / self.unit as i64
    }

    const fn bar_length(self) -> i64 {
        self.beat_length() * self.beats as i64
    }

    /// Длина такта.
    pub const fn bar(self) -> Beat {
        Beat(self.bar_length())
    }
}

/// Участок одного темпа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stretch {
    from: Beat,
    /// Начало участка в долях тика, умноженных на [`SHARED`]: целое число без округления.
    starts: i128,
    tempo: Tempo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MeterStretch {
    /// Номер такта, с которого действует размер.
    bar: i64,
    from: Beat,
    meter: Meter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum TempoError {
    #[error("tempo changes must go forward and start after the first beat")]
    ChangesOutOfOrder,
    #[error("meter changes must go forward and start after the first bar")]
    BarsOutOfOrder,
}

/// Место в такте; такты и доли считаются с нуля.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarPlace {
    pub bar: i64,
    pub beat: i64,
    /// Сколько мест прошло после начала доли.
    pub places: i64,
}

/// Карта темпа и размера. Нулевая доля — ноль проекта; до неё длится первый темп.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TempoMap {
    stretches: Vec<Stretch>,
    meters: Vec<MeterStretch>,
}

impl TempoMap {
    /// Темп один на весь проект.
    pub fn steady(tempo: Tempo, meter: Meter) -> Self {
        Self {
            stretches: vec![Stretch {
                from: Beat::ZERO,
                starts: 0,
                tempo,
            }],
            meters: vec![MeterStretch {
                bar: 0,
                from: Beat::ZERO,
                meter,
            }],
        }
    }

    /// Та же карта, где с доли `from` идёт другой темп.
    pub fn with_tempo(mut self, from: Beat, tempo: Tempo) -> Result<Self, TempoError> {
        let last = self.last_stretch();
        if from <= last.from {
            return Err(TempoError::ChangesOutOfOrder);
        }
        let starts = last.numerator_at(from);
        self.stretches.push(Stretch {
            from,
            starts,
            tempo,
        });
        Ok(self)
    }

    /// Та же карта, где с такта `bar` действует другой размер.
    pub fn with_meter(mut self, bar: i64, meter: Meter) -> Result<Self, TempoError> {
        let last = self.meters[self.meters.len() - 1];
        if bar <= last.bar {
            return Err(TempoError::BarsOutOfOrder);
        }
        let from = Beat(last.from.0 + (bar - last.bar) * last.meter.bar_length());
        self.meters.push(MeterStretch { bar, from, meter });
        Ok(self)
    }

    /// Участков не бывает меньше одного: первый ставит [`Self::steady`].
    fn last_stretch(&self) -> Stretch {
        self.stretches[self.stretches.len() - 1]
    }

    /// Первый тик музыкального места.
    pub fn time_of(&self, beat: Beat) -> ProjectTime {
        let next = self.stretches.partition_point(|known| known.from <= beat);
        let stretch = self.stretches[next.saturating_sub(1)];
        ProjectTime::from_ticks(to_i64(divide_up(stretch.numerator_at(beat), SHARED)))
    }

    /// Музыкальное место, которое идёт в этот момент.
    pub fn beat_at(&self, at: ProjectTime) -> Beat {
        let moment = i128::from(at.ticks()) * SHARED;
        let next = self
            .stretches
            .partition_point(|known| known.starts <= moment);
        let stretch = self.stretches[next.saturating_sub(1)];
        // Сетка участка мельче тика и считается от его начала, а не от нуля проекта.
        let inside = Lattice {
            ticks: stretch.tempo.0,
            places: 1,
        };
        Beat(stretch.from.0 + inside.place_at(moment - stretch.starts))
    }

    /// Сколько секунд длится `length` на каждом участке темпа и с какого момента так.
    pub(crate) fn lasting(&self, length: Beat) -> impl Iterator<Item = (ProjectTime, f64)> + '_ {
        self.stretches.iter().map(move |stretch| {
            let quarters = length.0 as f64 / BEAT_PLACES as f64;
            (
                self.time_of(stretch.from),
                quarters * 60.0 / stretch.tempo.bpm(),
            )
        })
    }

    /// Такт и доля в нём.
    pub fn bar_at(&self, beat: Beat) -> BarPlace {
        let next = self.meters.partition_point(|known| known.from <= beat);
        let known = self.meters[next.saturating_sub(1)];
        let inside = beat.0 - known.from.0;
        let (bar, beat) = (known.meter.bar_length(), known.meter.beat_length());
        BarPlace {
            bar: known.bar + inside.div_euclid(bar),
            beat: inside.rem_euclid(bar) / beat,
            places: inside.rem_euclid(bar) % beat,
        }
    }
}

impl Stretch {
    fn numerator_at(&self, beat: Beat) -> i128 {
        self.starts + i128::from(beat.0 - self.from.0) * self.tempo.0
    }
}

/// К чему привязан клип или событие. Смена темпа двигает только привязанное к долям.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Time(ProjectTime),
    Beat(Beat),
}

essence::essence! {
    enum Anchor { Time(part), Beat(part) }
}

impl Anchor {
    pub fn place(self, map: &TempoMap) -> ProjectTime {
        match self {
            Self::Time(at) => at,
            Self::Beat(beat) => map.time_of(beat),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::SampleRate;

    fn tempo(bpm: f64) -> Tempo {
        Tempo::from_bpm(bpm).unwrap()
    }

    fn quarters(count: i64) -> Beat {
        Beat::new(count, 0, 1)
    }

    fn wandering() -> TempoMap {
        let map = TempoMap::steady(tempo(120.0), Meter::COMMON);
        let map = map.with_tempo(quarters(8), tempo(97.3)).unwrap();
        map.with_tempo(Beat::new(21, 1, 3), tempo(173.77)).unwrap()
    }

    #[test]
    fn beats_come_back_from_time_through_every_change_of_tempo() {
        let map = wandering();
        for quarter in [-3, 0, 7, 8, 9, 21, 22, 100_000] {
            for (numerator, denominator) in [(0, 1), (1, 3), (2, 5), (6, 7), (255, 256)] {
                let beat = Beat::new(quarter, numerator, denominator);
                let start = map.time_of(beat);
                assert_eq!(map.beat_at(start), beat, "{beat:?}");
            }
        }
        // Две секунды на 120 ударах — четыре четверти, и это точное число тиков.
        assert_eq!(map.time_of(quarters(4)).ticks(), 2 * TICKS_PER_SECOND);
    }

    /// Темп меняется десять тысяч раз. Длина складывается без округлений на стыках: ответ тот же, что у
    /// суммы, посчитанной отдельно в дробях.
    #[test]
    fn ten_thousand_changes_of_tempo_add_no_error() {
        let bpm = |index: i64| 60.0 + (index % 97) as f64 * 1.37;
        let mut map = TempoMap::steady(tempo(bpm(0)), Meter::COMMON);
        let mut exact = tempo(bpm(0)).0;
        for index in 1..10_000 {
            map = map.with_tempo(quarters(index), tempo(bpm(index))).unwrap();
            exact += tempo(bpm(index)).0;
        }
        let end = map.time_of(quarters(10_000)).ticks();
        assert_eq!(i128::from(end), divide_up(exact, TEMPO_FRACTION));
        assert_eq!(map.beat_at(ProjectTime::from_ticks(end)), quarters(10_000));
    }

    /// Клип, закреплённый за временем видео, от смены темпа не сдвигается ни на отсчёт; закреплённый за
    /// долей едет вместе с ней.
    #[test]
    fn a_new_tempo_moves_only_what_is_tied_to_beats() {
        let rate = SampleRate::new(48_000).unwrap();
        let (slow, fast) = (
            TempoMap::steady(tempo(60.0), Meter::COMMON),
            TempoMap::steady(tempo(120.0), Meter::COMMON),
        );
        let clip = Anchor::Time(rate.start_of(123_457));
        let note = Anchor::Beat(quarters(4));
        let heard = |anchor: Anchor, map| rate.frame_at(anchor.place(map));
        assert_eq!((heard(clip, &slow), heard(clip, &fast)), (123_457, 123_457));
        assert_eq!((heard(note, &slow), heard(note, &fast)), (192_000, 96_000));
    }

    #[test]
    fn bars_follow_the_meter() {
        let map = TempoMap::steady(tempo(120.0), Meter::COMMON);
        let map = map.with_meter(2, Meter::new(7, 8).unwrap()).unwrap();
        let place = |bar, beat, places| BarPlace { bar, beat, places };
        assert_eq!(map.bar_at(quarters(5)), place(1, 1, 0));
        assert_eq!(map.bar_at(quarters(8)), place(2, 0, 0));
        // Семь восьмых — три с половиной четверти.
        assert_eq!(map.bar_at(Beat::new(11, 1, 2)), place(3, 0, 0));
        assert_eq!(map.bar_at(quarters(-1)), place(-1, 3, 0));
        assert_eq!(
            map.with_meter(1, Meter::COMMON),
            Err(TempoError::BarsOutOfOrder)
        );
        assert_eq!(Meter::new(4, 3), None);
    }

    #[test]
    fn unplayable_tempos_are_refused() {
        for bpm in [0.0, -120.0, f64::NAN, f64::INFINITY, 1000.0] {
            assert_eq!(Tempo::from_bpm(bpm), None, "{bpm}");
        }
        assert!((tempo(128.5).bpm() - 128.5).abs() < 1e-9);
        let map = TempoMap::steady(tempo(120.0), Meter::COMMON);
        assert_eq!(
            map.with_tempo(Beat::ZERO, tempo(90.0)),
            Err(TempoError::ChangesOutOfOrder)
        );
    }
}
