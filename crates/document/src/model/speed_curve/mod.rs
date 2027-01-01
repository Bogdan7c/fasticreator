//! Скорость клипа, которая меняется по ходу материала.
//!
//! Точки стоят на моментах материала, а не монтажа. Поэтому «замедли на прыжке» остаётся на
//! прыжке, что бы ни случилось со скоростью до него, а разрез и обрезка ничего не
//! пересчитывают: каждый кусок клипа — окно в одну и ту же кривую.
//!
//! Между точками скорость постоянна, вокруг точки она плавно переходит от одной к другой.
//! Переход хранится лесенкой из коротких ступеней постоянной скорости: на ней время монтажа и
//! время материала переводятся друг в друга точно и в обе стороны, а просмотр, звук и модель
//! не могут понять кривую по-разному.
mod presets;

pub use presets::{Focus, SpeedPreset};

use crate::model::error::ModelError;
use crate::model::inherit::inherits;
use crate::model::keyframe::{Easing, EasingPreset};
use crate::model::project::Speed;
use crate::model::time::{TICKS_PER_SECOND, Time};
use crate::model::weight::weighs;
use std::{ops::RangeInclusive, sync::Arc};

/// Ступеней в одном переходе: соседние отличаются меньше чем на полтона даже при разгоне
/// в сто раз, поэтому лесенку не слышно.
const RAMP_STEPS: u32 = 96;
/// Больше точек руками не поставить; предел защищает от испорченного файла.
const MAX_POINTS: usize = 256;
/// Скорости, которые ставятся руками: медленнее картинка превращается в слайды, быстрее
/// декодер не успевает за показом.
pub const SPEED_RANGE: RangeInclusive<f32> = 0.1..=10.0;
/// Столько материала по каждую сторону новой точки занимает переход.
const DEFAULT_REACH: Time = Time::from_ticks(TICKS_PER_SECOND / 4);

/// Что делать с высотой звука, когда скорость не обычная.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SoundPitch {
    /// Голос остаётся голосом: меняется только темп.
    #[default]
    Keep,
    /// Высота идёт за скоростью, как у пластинки.
    FollowSpeed,
}

/// Чем занять моменты, на которые у файла нет своего кадра.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FrameFill {
    /// Повторить ближайший кадр.
    #[default]
    Repeat,
    /// Смешать соседние: замедление плавнее, а быстрые участки смазываются, как при съёмке.
    Blend,
    /// Нарисовать нейросетью: предметы едут, а не растворяются.
    Smooth,
}

essence::essence! {
    enum FrameFill { Repeat, Blend, Smooth }
}

/// Как показывать и озвучивать клип, у которого скорость не обычная.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpeedRendering {
    pub pitch: SoundPitch,
    pub frames: FrameFill,
}

essence::essence! {
    struct SpeedRendering { frames }
    apart {
        pitch: "это звук",
    }
}

inherits!(SpeedRendering { pitch, frames; });

/// Как скорость переходит через точку.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeedRamp {
    /// Сколько материала до точки и после неё занимает переход. Ноль с обеих сторон — рывок.
    pub before: Time,
    pub after: Time,
    pub easing: Easing,
}

essence::essence! {
    struct SpeedRamp { before, after, easing }
}

impl Default for SpeedRamp {
    fn default() -> Self {
        Self {
            before: DEFAULT_REACH,
            after: DEFAULT_REACH,
            easing: EasingPreset::SmoothBoth.easing(),
        }
    }
}

/// Точка, с которой начинается участок со своей скоростью.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeedPoint {
    /// Момент материала.
    pub at: Time,
    /// Скорость после точки.
    pub speed: Speed,
    pub ramp: SpeedRamp,
}

essence::essence! {
    struct SpeedPoint { at, speed, ramp }
}

/// Отрезок постоянной скорости: от `source` до начала следующего.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Step {
    source: f64,
    /// Время монтажа от начала первой ступени.
    clock: f64,
    speed: f64,
}

/// Скорость клипа целиком: участок до первой точки и сами точки.
#[derive(Clone)]
pub struct SpeedCurve {
    first: Speed,
    points: Vec<SpeedPoint>,
    /// Посчитано из полей выше; пусто при постоянной скорости.
    steps: Arc<[Step]>,
}

essence::essence! {
    struct SpeedCurve { first, points }
    apart {
        steps: "следует из точек",
    }
}

/// Сотни ступеней в сообщении об ошибке закрыли бы её саму.
impl std::fmt::Debug for SpeedCurve {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("SpeedCurve")
            .field("first", &self.first)
            .field("points", &self.points)
            .finish_non_exhaustive()
    }
}

/// Ступени — следствие точек, сравнивать их незачем.
impl PartialEq for SpeedCurve {
    fn eq(&self, other: &Self) -> bool {
        self.first == other.first && self.points == other.points
    }
}

impl From<Speed> for SpeedCurve {
    fn from(speed: Speed) -> Self {
        Self {
            first: speed,
            points: Vec::new(),
            steps: Arc::default(),
        }
    }
}

impl SpeedCurve {
    /// Собирает кривую и проверяет точки: порядок, повторы, время и скорости. Одной постоянной
    /// скорости пределы не касаются: такие проекты открывались и раньше.
    pub fn new(first: Speed, mut points: Vec<SpeedPoint>) -> Result<Self, ModelError> {
        points.sort_by_key(|point| point.at.ticks());
        let repeated = points.windows(2).any(|pair| pair[0].at == pair[1].at);
        let negative = points.iter().any(|point| {
            point.at.is_negative()
                || point.ramp.before.is_negative()
                || point.ramp.after.is_negative()
        });
        let allowed = |speed: Speed| SPEED_RANGE.contains(&(speed.ratio().as_f64() as f32));
        let too_unusual = !points.is_empty()
            && !(allowed(first) && points.iter().all(|point| allowed(point.speed)));
        if repeated || negative || too_unusual || points.len() > MAX_POINTS {
            return Err(ModelError::InvalidSpeed);
        }
        Ok(Self::assembled(first, points))
    }

    /// Точки уже по порядку и без повторов.
    fn assembled(first: Speed, points: Vec<SpeedPoint>) -> Self {
        let steps = steps_of(first, &points).into();
        Self {
            first,
            points,
            steps,
        }
    }

    /// Скорость, если она одна на весь клип.
    pub fn constant(&self) -> Option<Speed> {
        self.points.is_empty().then_some(self.first)
    }

    pub fn is_normal(&self) -> bool {
        self.constant() == Some(Speed::NORMAL)
    }

    pub const fn first(&self) -> Speed {
        self.first
    }

    pub fn points(&self) -> &[SpeedPoint] {
        &self.points
    }

    /// Участков на один больше, чем точек: нулевой идёт до первой точки.
    pub fn section_speed(&self, section: usize) -> Option<Speed> {
        match section.checked_sub(1) {
            None => Some(self.first),
            Some(point) => self.points.get(point).map(|point| point.speed),
        }
    }

    /// Номер участка, на котором лежит момент материала.
    pub fn section_at(&self, source: Time) -> usize {
        self.points.partition_point(|point| point.at <= source)
    }

    /// Моменты, где переход через точку на самом деле начинается и кончается. Соседние переходы
    /// не заходят друг на друга, поэтому тесно стоящим достаётся меньше, чем записано.
    pub fn ramp_span(&self, point: usize) -> Option<(Time, Time)> {
        let here = self.points.get(point)?;
        let (before, after) = fitted_reach(&self.points, point);
        Some((shifted(here.at, -before), shifted(here.at, after)))
    }

    /// Мгновенная скорость в момент материала.
    pub fn speed_at(&self, source: Time) -> f64 {
        match self.step_at_source(source.ticks() as f64) {
            Some(step) => step.speed,
            None => self.first.ratio().as_f64(),
        }
    }

    /// Момент материала через `by` времени монтажа после момента `from`; назад — отрицательное.
    pub fn advance(&self, from: Time, by: Time) -> Time {
        if self.points.is_empty() {
            let passed = by.multiplied_saturating(self.first.ratio());
            return Time::from_ticks(from.ticks().saturating_add(passed.ticks()));
        }
        let clock = self.clock_of(from.ticks() as f64) + by.ticks() as f64;
        Time::from_ticks(self.source_of(clock).round() as i64)
    }

    /// Самое большое время монтажа, за которое клип, начав с `from`, не выйдет за `to`.
    pub fn length_between(&self, from: Time, to: Time) -> Time {
        let material = Time::from_ticks(to.ticks().saturating_sub(from.ticks()));
        let rounded = if self.points.is_empty() {
            material.divided_saturating(self.first.ratio())
        } else {
            let passed = self.clock_of(to.ticks() as f64) - self.clock_of(from.ticks() as f64);
            Time::from_ticks(passed.round() as i64)
        };
        // Округление могло увести на тик дальше, чем есть материала.
        if self.advance(from, rounded) > to {
            Time::from_ticks(rounded.ticks() - 1)
        } else {
            rounded
        }
    }

    /// Отрезки постоянной скорости: начало в материале, время монтажа от произвольного общего
    /// нуля и скорость. Первый и последний продолжаются за свои края.
    pub(super) fn steps(&self) -> impl DoubleEndedIterator<Item = (f64, f64, f64)> + '_ {
        self.steps
            .iter()
            .map(|step| (step.source, step.clock, step.speed))
    }

    /// Время монтажа в общей для кривой шкале.
    pub(super) fn clock_of(&self, source: f64) -> f64 {
        self.step_at_source(source)
            .map_or(source / self.first.ratio().as_f64(), |step| {
                step.clock + (source - step.source) / step.speed
            })
    }

    fn source_of(&self, clock: f64) -> f64 {
        let next = self.steps.partition_point(|step| step.clock <= clock);
        self.steps
            .get(next.saturating_sub(1))
            .map_or(clock * self.first.ratio().as_f64(), |step| {
                step.source + (clock - step.clock) * step.speed
            })
    }

    fn step_at_source(&self, source: f64) -> Option<&Step> {
        let next = self.steps.partition_point(|step| step.source <= source);
        self.steps.get(next.saturating_sub(1))
    }

    /// Наименьшая и наибольшая скорость участков.
    pub fn extremes(&self) -> (f64, f64) {
        let sections = std::iter::once(self.first).chain(self.points.iter().map(|at| at.speed));
        sections
            .map(|speed| speed.ratio().as_f64())
            .fold((f64::INFINITY, 0.0), |(slowest, fastest), speed| {
                (slowest.min(speed), fastest.max(speed))
            })
    }

    /// Другая скорость участка. Номера, которого нет, правка не замечает.
    #[must_use]
    pub fn with_section_speed(&self, section: usize, speed: Speed) -> Self {
        let mut points = self.points.clone();
        let mut first = self.first;
        match section.checked_sub(1) {
            None => first = speed,
            Some(point) => {
                if let Some(point) = points.get_mut(point) {
                    point.speed = speed;
                }
            }
        }
        Self::assembled(first, points)
    }

    /// Новая точка делит участок надвое. Обе части идут с прежней скоростью, поэтому сама по
    /// себе точка ничего не меняет. `None` — в этом моменте точка уже есть.
    #[must_use]
    pub fn with_point(&self, at: Time) -> Option<Self> {
        let speed = self.section_speed(self.section_at(at))?;
        let mut points = self.points.clone();
        points.push(SpeedPoint {
            at,
            speed,
            ramp: SpeedRamp::default(),
        });
        Self::new(self.first, points).ok()
    }

    /// Без точки её участок продолжает предыдущий.
    #[must_use]
    pub fn without_point(&self, point: usize) -> Self {
        let mut points = self.points.clone();
        if point < points.len() {
            points.remove(point);
        }
        Self::assembled(self.first, points)
    }

    /// Точка на новом моменте. Соседние точки она не перескакивает: `gap` — ближе не подойти.
    #[must_use]
    pub fn with_point_at(&self, point: usize, at: Time, gap: Time) -> Self {
        let mut points = self.points.clone();
        let low = point
            .checked_sub(1)
            .and_then(|previous| points.get(previous))
            .map_or(0, |previous| {
                previous.at.ticks().saturating_add(gap.ticks())
            });
        let high = points
            .get(point + 1)
            .map_or(i64::MAX, |next| next.at.ticks().saturating_sub(gap.ticks()));
        if let Some(moved) = points.get_mut(point)
            && low <= high
        {
            moved.at = Time::from_ticks(at.ticks().clamp(low, high));
        }
        Self::assembled(self.first, points)
    }

    #[must_use]
    pub fn with_ramp(&self, point: usize, ramp: SpeedRamp) -> Self {
        let mut points = self.points.clone();
        if let Some(point) = points.get_mut(point) {
            point.ramp = SpeedRamp {
                before: ramp.before.max(Time::ZERO),
                after: ramp.after.max(Time::ZERO),
                easing: ramp.easing,
            };
        }
        Self::assembled(self.first, points)
    }

    /// Весь ход во столько раз быстрее. Форма кривой дороже точного множителя: если участок
    /// вышел бы за допустимые скорости, множитель уменьшается для всех.
    #[must_use]
    pub fn accelerated(&self, times: f64) -> Self {
        let (slowest, fastest) = self.extremes();
        let least = f64::from(*SPEED_RANGE.start()) / slowest;
        let most = f64::from(*SPEED_RANGE.end()) / fastest;
        let times = times.clamp(least.min(1.0), most.max(1.0));
        let change = |speed: Speed| {
            let wanted = speed.ratio().as_f64() * times;
            Speed::from_multiplier(wanted as f32).unwrap_or(speed)
        };
        let mut points = self.points.clone();
        for point in &mut points {
            point.speed = change(point.speed);
        }
        Self::assembled(change(self.first), points)
    }
}

fn shifted(at: Time, by: f64) -> Time {
    Time::from_ticks(at.ticks().saturating_add(by.round() as i64))
}

/// Сколько материала достаётся переходу точки с каждой стороны, в тиках.
fn fitted_reach(points: &[SpeedPoint], index: usize) -> (f64, f64) {
    let here = &points[index];
    let share = |own: Time, other: Option<Time>, room: f64| {
        let own = own.ticks() as f64;
        let wanted = own + other.map_or(0.0, |other| other.ticks() as f64);
        if wanted > room {
            own * room / wanted
        } else {
            own
        }
    };
    let distance = |from: &SpeedPoint, to: &SpeedPoint| (to.at.ticks() - from.at.ticks()) as f64;
    let before = match index.checked_sub(1).map(|previous| &points[previous]) {
        Some(previous) => share(
            here.ramp.before,
            Some(previous.ramp.after),
            distance(previous, here),
        ),
        // Перед началом материала переходу взяться неоткуда.
        None => share(here.ramp.before, None, here.at.ticks() as f64),
    };
    let after = match points.get(index + 1) {
        Some(next) => share(
            here.ramp.after,
            Some(next.ramp.before),
            distance(here, next),
        ),
        None => here.ramp.after.ticks() as f64,
    };
    (before, after)
}

/// Раскладывает кривую на отрезки постоянной скорости.
fn steps_of(first: Speed, points: &[SpeedPoint]) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    if points.is_empty() {
        return steps;
    }
    let mut lay = |source: f64, speed: f64| {
        let clock = steps.last().map_or(0.0, |last: &Step| {
            last.clock + (source - last.source) / last.speed
        });
        steps.push(Step {
            source,
            clock,
            speed,
        });
    };
    let mut current = first.ratio().as_f64();
    lay(0.0, current);
    for (index, point) in points.iter().enumerate() {
        let next = point.speed.ratio().as_f64();
        let (before, after) = fitted_reach(points, index);
        let (start, width) = (point.at.ticks() as f64 - before, before + after);
        // Без ширины или без разницы скоростей переходить не через что.
        if width >= f64::from(RAMP_STEPS) && next != current {
            for step in 0..RAMP_STEPS {
                let share = |step: f64| step / f64::from(RAMP_STEPS);
                let middle = share(f64::from(step) + 0.5);
                let progress = point.ramp.easing.progress(middle).clamp(0.0, 1.0);
                lay(
                    start + width * share(f64::from(step)),
                    current + (next - current) * progress,
                );
            }
            lay(start + width, next);
        } else {
            lay(point.at.ticks() as f64, next);
        }
        current = next;
    }
    steps
}

weighs!(SpeedCurve {
    heap: [],
    lists: [points],
    plain: [first],
    shared: [steps],
});

#[cfg(test)]
mod tests;
