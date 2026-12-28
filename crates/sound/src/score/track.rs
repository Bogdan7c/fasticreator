//! Кривая одной ручки в отсчётах: значение и накопленная фаза в любом месте без проигрывания с начала.
use super::{Course, Point};
use crate::{
    node::{factory_signal, may_glide, signal},
    time::SampleRate,
    wave::Phase,
};
use property::{Knob, KnobValue};
use std::ops::RangeInclusive;

/// Точка кривой на своём отсчёте.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Knot {
    frame: i64,
    value: f32,
    course: Course,
}

/// Кусок кривой внутри блока. Место отсчитывается от начала блока, поэтому шейдеру хватает 32 бит, а
/// значение в отсчёте не зависит от того, как звук нарезан на блоки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    /// Отсчёт, с которого кусок действует. У первого куска бывает раньше блока.
    pub begins: i32,
    /// Где началась линия, частью которой кусок является. Бывает задолго до блока.
    pub line_start: i32,
    /// Длина этой линии. Ноль — значение стоит на `from`.
    pub line_length: u32,
    pub from: f32,
    pub to: f32,
    /// Фаза на отсчёте `begins`, её шаг за отсчёт и на сколько растёт сам шаг, в оборотах.
    pub phase: Phase,
    pub phase_step: Phase,
    pub phase_ramp: f32,
}

impl Segment {
    pub fn value_at(&self, frame: i32) -> f32 {
        if self.line_length == 0 {
            return self.from;
        }
        let passed = frame.wrapping_sub(self.line_start) as f32;
        self.from + (self.to - self.from) * (passed / self.line_length as f32)
    }

    pub fn phase_at(&self, frame: i32) -> Phase {
        let passed = frame.wrapping_sub(self.begins).cast_unsigned();
        self.phase.after(passed, self.phase_step, self.phase_ramp)
    }
}

/// Фаза считается от мест, стоящих через столько отсчётов: дальше шаг, округлённый до доли оборота, увёл бы её.
/// Места отмерены от нуля проекта, а не от начала блока, поэтому нарезка на блоки не меняет ни одного бита.
const STEADY_REACH: i64 = 1024;
/// То же для растущей частоты: прибавка фазы считается дробным числом, и ей нужна точность.
const RAMP_REACH: i64 = 64;

/// Столько кусков одной кривой помещается в таблицу блока, и столько же ударов и нот сверх тех, что уже звучат. Кривая
/// даёт не больше куска на отсчёт, поэтому её блок не длиннее этого помещается всегда. Ударов на один отсчёт
/// приходится сколько угодно, и частые делят блок ещё мельче.
pub(crate) const CHANGES_AT_ONCE: u32 = 256;

/// Кривая ручки на одной частоте.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Track {
    knots: Vec<Knot>,
    /// Обороты, накопленные к каждой точке от нуля проекта. Пусто, если фаза ручке не нужна.
    turns: Vec<f64>,
    rate: SampleRate,
    may_glide: bool,
}

/// Нужна ли ручке фаза.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Accumulates {
    Yes,
    No,
}

impl Track {
    pub(super) fn new(
        knob: &Knob,
        points: &[Point],
        rate: SampleRate,
        accumulates: Accumulates,
    ) -> Self {
        let may_glide = may_glide(knob);
        let mut ordered: Vec<&Point> = points.iter().collect();
        // Сортировка устойчивая: совпавшие точки остаются в порядке списка.
        ordered.sort_by_key(|point| point.at);
        let mut knots: Vec<Knot> = Vec::with_capacity(ordered.len().max(1));
        for point in ordered {
            // Не число ручка не примет: такой точки как будто и нет.
            let Some(value) = signal(knob, &knob_value(knob, point.value)) else {
                continue;
            };
            let course = if may_glide {
                point.course
            } else {
                Course::Step
            };
            knots.push(Knot {
                frame: rate.frame_at(point.at),
                value,
                course,
            });
        }
        if knots.is_empty() {
            knots.push(Knot {
                frame: 0,
                value: factory_signal(knob),
                course: Course::Step,
            });
        }
        let mut track = Self {
            knots,
            turns: Vec::new(),
            rate,
            may_glide,
        };
        if accumulates == Accumulates::Yes {
            let first = track.knots[0];
            let before = f64::from(first.value) * first.frame as f64 / f64::from(rate.hertz());
            track.count_turns(before);
        }
        track
    }

    /// Складывает обороты от точки к точке; к первой их накопилось `before`.
    fn count_turns(&mut self, before: f64) {
        self.turns.clear();
        self.turns.push(before);
        for index in 1..self.knots.len() {
            let passed = self.knots[index].frame - self.knots[index - 1].frame;
            let sum = self.turns[index - 1] + self.turns_after(index - 1, passed);
            self.turns.push(sum);
        }
    }

    /// Точка, от которой идёт значение отсчёта. `None` — отсчёт раньше первой.
    fn knot_before(&self, frame: i64) -> Option<usize> {
        let next = self.knots.partition_point(|knot| knot.frame <= frame);
        next.checked_sub(1)
    }

    /// Точка, к которой от точки `index` идёт линия.
    fn line_from(&self, index: usize) -> Option<Knot> {
        let next = *self.knots.get(index + 1)?;
        (self.knots[index].course == Course::Line).then_some(next)
    }

    pub(super) fn value_at(&self, frame: i64) -> f32 {
        let Some(index) = self.knot_before(frame) else {
            return self.knots[0].value;
        };
        let knot = self.knots[index];
        match self.line_from(index) {
            Some(next) => {
                let share = (frame - knot.frame) as f32 / (next.frame - knot.frame) as f32;
                knot.value + (next.value - knot.value) * share
            }
            None => knot.value,
        }
    }

    /// Обороты за `passed` отсчётов после точки: сумма значений ручки, делённая на частоту.
    fn turns_after(&self, index: usize, passed: i64) -> f64 {
        let knot = self.knots[index];
        let passed = passed as f64;
        let steady = f64::from(knot.value) * passed;
        let grown = self.growth_from(index) * passed * (passed - 1.0) * 0.5;
        (steady + grown) / f64::from(self.rate.hertz())
    }

    /// На сколько значение растёт за отсчёт после точки.
    fn growth_from(&self, index: usize) -> f64 {
        let knot = self.knots[index];
        // У совпавших точек линии между ними нет.
        let line = self.line_from(index);
        let line = line.filter(|next| next.frame > knot.frame);
        line.map_or(0.0, |next| {
            f64::from(next.value - knot.value) / (next.frame - knot.frame) as f64
        })
    }

    fn turns_at(&self, frame: i64) -> f64 {
        match self.knot_before(frame) {
            Some(index) => {
                self.turns[index] + self.turns_after(index, frame - self.knots[index].frame)
            }
            None => {
                let left = (self.knots[0].frame - frame) as f64;
                self.turns[0] - f64::from(self.knots[0].value) * left / f64::from(self.rate.hertz())
            }
        }
    }

    /// Дописывает куски, действующие на отсчётах `first..first + frames`.
    pub(super) fn segments(&self, first: i64, frames: u32, segments: &mut Vec<Segment>) {
        let end = first + i64::from(frames);
        let mut at = first;
        while at < end {
            let index = self.knot_before(at);
            let next = index.map_or(0, |index| index + 1);
            let mut until = self.knots.get(next).map_or(i64::MAX, |knot| knot.frame);
            let mut begins = index.map_or(i64::MIN, |index| self.knots[index].frame);
            if self.turns.is_empty() {
                begins = begins.max(at);
            } else {
                let is_line = index.is_some_and(|index| self.line_from(index).is_some());
                let reach = if is_line { RAMP_REACH } else { STEADY_REACH };
                let anchor = at.div_euclid(reach) * reach;
                begins = begins.max(anchor);
                until = until.min(anchor + reach);
            }
            segments.push(self.segment(index, begins, first));
            at = until.min(end);
        }
    }

    /// Сколько кусков даст кривая на этих отсчётах, с запасом.
    pub(super) fn changes(&self, first: i64, frames: u32) -> usize {
        let end = first + i64::from(frames);
        let before = self.knots.partition_point(|knot| knot.frame <= first);
        let inside = self.knots.partition_point(|knot| knot.frame < end);
        let steady = if self.turns.is_empty() {
            0
        } else {
            i64::from(frames) / RAMP_REACH + 1
        };
        let changes = inside.saturating_sub(before) + steady as usize + 1;
        // Совпавшие точки дают один кусок: больше одного на отсчёт не бывает.
        changes.min(frames as usize)
    }

    fn segment(&self, index: Option<usize>, at: i64, first: i64) -> Segment {
        let standing = index.map_or(self.knots[0].value, |index| self.knots[index].value);
        let mut segment = Segment {
            begins: offset(at, first),
            line_start: 0,
            line_length: 0,
            from: standing,
            to: standing,
            phase: Phase::default(),
            phase_step: Phase::default(),
            phase_ramp: 0.0,
        };
        if let Some(index) = index
            && let Some(next) = self.line_from(index)
        {
            let knot = self.knots[index];
            // Начало слишком давней линии в 32 бита не помещается: она делится на равные части.
            let start = knot.frame + (at - knot.frame) / FARTHEST * FARTHEST;
            let end = next.frame.min(start + FARTHEST * 2);
            segment.line_start = offset(start, first);
            segment.line_length = u32::try_from(end - start).unwrap_or(u32::MAX);
            segment.from = self.value_at(start);
            segment.to = if end == next.frame {
                next.value
            } else {
                self.value_at(end)
            };
        }
        if !self.turns.is_empty() {
            let hertz = f64::from(self.rate.hertz());
            let growth = index.map_or(0.0, |index| self.growth_from(index));
            let passed = index.map_or(0, |index| at - self.knots[index].frame);
            let value = f64::from(standing) + growth * passed as f64;
            segment.phase = Phase::of_turns(self.turns_at(at));
            segment.phase_step = Phase::step(value / hertz);
            segment.phase_ramp = (growth / hertz) as f32;
        }
        segment
    }

    /// Наибольшее значение за всё звучание.
    pub(super) fn peak(&self) -> f32 {
        let values = self.knots.iter().map(|knot| knot.value);
        values.fold(f32::NEG_INFINITY, f32::max)
    }

    /// Наибольшее значение на отсчётах `places`. Между точками кривая идёт по прямой, поэтому краёв и точек хватает.
    pub(super) fn peak_within(&self, places: &RangeInclusive<i64>) -> f32 {
        let inside = self
            .knots
            .iter()
            .filter(|knot| places.contains(&knot.frame));
        let edges = [places.start(), places.end()].map(|edge| self.value_at(*edge));
        let values = inside.map(|knot| knot.value).chain(edges);
        values.fold(f32::NEG_INFINITY, f32::max)
    }

    /// Та же кривая, но до отсчёта `at` она шла как `before`, а новое значение набирает за `glide`
    /// отсчётов. Фаза продолжается с того, на чём остановилась.
    pub(super) fn after(&self, before: &Self, at: i64, glide: u32, kept_from: i64) -> Self {
        let mut knots: Vec<Knot> = Vec::new();
        let first_kept = before.knot_before(kept_from).unwrap_or(0);
        let past = before.knots[first_kept..].iter();
        knots.extend(past.take_while(|knot| knot.frame < at));
        let glides = self.may_glide && glide > 0;
        let landed = if glides { at + i64::from(glide) } else { at };
        knots.push(Knot {
            frame: at,
            value: before.value_at(at),
            course: if glides { Course::Line } else { Course::Step },
        });
        let index = self.knot_before(landed);
        knots.push(Knot {
            frame: landed,
            value: self.value_at(landed),
            course: index.map_or(Course::Step, |index| self.knots[index].course),
        });
        let rest = self.knots.iter().filter(|knot| knot.frame > landed);
        knots.extend(rest);
        let mut track = Self {
            knots,
            turns: Vec::new(),
            rate: self.rate,
            may_glide: self.may_glide,
        };
        if !before.turns.is_empty() {
            track.count_turns(before.turns_at(track.knots[0].frame));
        }
        track
    }

    /// Звучат ли обе кривые одинаково начиная с отсчёта `at`.
    pub(super) fn agrees_from(&self, other: &Self, at: i64) -> bool {
        let rest = |track: &Self| -> Vec<Knot> {
            let knots = track.knots.iter().filter(|knot| knot.frame > at);
            knots.copied().collect()
        };
        let course = |track: &Self| {
            let index = track.knot_before(at);
            index.map_or(Course::Step, |index| track.knots[index].course)
        };
        let phases = self.turns.is_empty() || self.turns_at(at) == other.turns_at(at);
        self.value_at(at) == other.value_at(at)
            && course(self) == course(other)
            && phases
            && rest(self) == rest(other)
    }
}

/// Самое далёкое место, которое ещё записывают относительно блока: шесть часов на 48 кГц.
const FARTHEST: i64 = 1 << 30;

/// Место относительно начала блока.
fn offset(frame: i64, first: i64) -> i32 {
    let apart = frame.saturating_sub(first);
    // Прижимать здесь нечего: давние линии укорочены до `FARTHEST`, а остальное лежит внутри блока.
    apart.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Число из партитуры как значение ручки её вида.
fn knob_value(knob: &Knob, value: f32) -> KnobValue {
    match knob.kind() {
        property::KnobKind::Flag { .. } => KnobValue::Flag(value >= 0.5),
        property::KnobKind::Choice(choice) => {
            let index = value.max(0.0).round() as usize;
            let last = choice.options().len().saturating_sub(1);
            let option = choice.options().get(index.min(last));
            option.map_or(KnobValue::Number(f32::NAN), |option| {
                KnobValue::Choice(option.id)
            })
        }
        _ => KnobValue::Number(value),
    }
}
