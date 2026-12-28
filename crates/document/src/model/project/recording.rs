//! Снятое движение ложится в клип: дубль, который человек провёл рукой, и связь, которую разорвали.
//!
//! Рука дрожит, а мышь отвечает толчками, поэтому дубль сперва сглаживается, а потом превращается в
//! несколько ключей ([`recorded`]). Их можно править дальше, как поставленные вручную.
use super::{Clip, ClipOpError, EditOutcome, Project};
use crate::model::{
    ids::ClipId,
    keyframe::{
        KeyValue, Keyframe, KeyframeError, KeyframeParameter, KeyframeTrack, MotionPath,
        StyleParameter, recorded,
    },
    mask::MaskVector,
    time::Time,
};
use property::{Knob, KnobKind, KnobValue, Unit};

/// Разница, которой не видно, в долях хода ползунка.
const INVISIBLE_SHARE: f32 = 0.001;
/// То же для места, в пикселях проекта.
const INVISIBLE_PIXELS: f32 = 0.25;

/// Одна ручка, которую вели рукой: что было видно и когда. Времена — от начала клипа, по порядку.
#[derive(Debug, Clone, PartialEq)]
pub struct KnobTake {
    pub parameter: KeyframeParameter,
    pub samples: Vec<(Time, KnobValue)>,
}

/// Как из движения руки получаются ключи.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandCare {
    /// На сколько времени в обе стороны сглаживается дрожь. Ноль — как есть.
    pub smoothing: Time,
    /// Насколько ключам можно отойти от руки: доля хода ползунка, а у места — высоты кадра.
    pub looseness: f32,
}

/// Снятое движение: по значению на каждый момент.
pub(super) struct Shot<'a> {
    pub(super) moments: &'a [Time],
    pub(super) values: &'a [KnobValue],
    /// Насколько ключам можно отойти от снятого, в единицах ручки.
    pub(super) tolerance: f32,
}

/// Что делать с прежними ключами вне снятого отрезка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rest {
    /// Снято всё движение клипа целиком.
    Dropped,
    /// Перезаписан только отрезок: до и после него всё как было.
    Kept,
}

impl Clip {
    /// Ручки, движение которых можно записать рукой.
    pub fn recordable_knobs(&self) -> Vec<KeyframeParameter> {
        let volume = KeyframeParameter::Style(StyleParameter::Volume);
        let is_sound = self.has_material() && self.motion_subject().is_none();
        let knobs = self.leading_knobs().into_iter();
        let knobs = knobs.chain(is_sound.then_some(volume));
        // Кривую и сетку рука меняет по точке, а не ведёт: по ключу на кадр никому не нужно.
        knobs
            .filter(|knob| {
                let value = self.parameter_at(*knob, self.start());
                value.is_some_and(|value| recorded::is_led_by_hand(&value))
            })
            .collect()
    }

    /// Разница, которой у этой ручки не видно.
    pub(super) fn invisible(&self, parameter: KeyframeParameter) -> f32 {
        if self.is_in_pixels(parameter) {
            return INVISIBLE_PIXELS;
        }
        self.slider_way(parameter) * INVISIBLE_SHARE
    }

    /// Место, размер или сдвиг в пикселях проекта: место клипа, зоны копий, хвоста выноски.
    fn is_in_pixels(&self, parameter: KeyframeParameter) -> bool {
        let is_pair = || match self.knob_of(parameter).map(Knob::kind) {
            Some(KnobKind::Vector(vector)) => vector.unit() == Unit::Pixels,
            _ => false,
        };
        parameter == KeyframeParameter::Position || is_pair()
    }

    /// Длина хода ползунка. У цвета и точки каждая часть идёт от нуля до единицы.
    fn slider_way(&self, parameter: KeyframeParameter) -> f32 {
        match self.knob_of(parameter).map(Knob::kind) {
            Some(KnobKind::Number(number)) => number.slider().most - number.slider().least,
            _ => 1.0,
        }
    }

    /// Кладёт снятое движение ручки ключами. Стоячая ручка получает одно значение, а не ключ.
    pub(super) fn put_shot(&mut self, parameter: KeyframeParameter, shot: &Shot<'_>, rest: Rest) {
        let Some(first) = shot.values.first() else {
            return;
        };
        self.set_constant(parameter, first);
        let numbers = || {
            let numbers = shot.values.iter().filter_map(KnobValue::number);
            recorded::number_track(shot.moments, &numbers.collect::<Vec<_>>(), shot.tolerance)
        };
        match parameter {
            KeyframeParameter::Position => {
                let places = shot.values.iter().filter_map(|value| {
                    let &[x, y] = value.vector()? else {
                        return None;
                    };
                    Some(MaskVector::new(x, y))
                });
                let places: Vec<_> = places.collect();
                let taken = recorded::path_track(shot.moments, &places, shot.tolerance);
                let taken = shot.laid_over(self.keyframes.path().track(), taken, rest);
                let taken = match rest {
                    Rest::Dropped => recorded::path_without_idle_ends(taken),
                    Rest::Kept => taken,
                };
                *self.keyframes.path_mut() = MotionPath::new(taken);
            }
            KeyframeParameter::Style(key) => {
                shot.lay(self.keyframes.numbers_mut(), key, numbers(), rest);
            }
            KeyframeParameter::Effect { effect, key } => {
                if let Some(instance) = self.effects.instance_mut(effect) {
                    let taken = recorded::knob_track(shot.moments, shot.values, shot.tolerance);
                    shot.lay(instance.keyframes_mut(), key, taken, rest);
                }
            }
            KeyframeParameter::Mask { mask, parameter } => {
                if let Some(mask) = self.mask_mut(mask) {
                    shot.lay(mask.keyframes_mut(), parameter, numbers(), rest);
                }
            }
            KeyframeParameter::Text(key) => {
                if let Some(text) = self.text_presentation.as_deref_mut() {
                    shot.lay(text.keyframes_mut(), key, numbers(), rest);
                }
            }
            KeyframeParameter::Shape(key) => {
                if let Some(shape) = self.shape_mut() {
                    let taken = recorded::knob_track(shot.moments, shot.values, shot.tolerance);
                    shot.lay(shape.keyframes_mut(), key, taken, rest);
                }
            }
            KeyframeParameter::Paint(key) => {
                if let Some(repaint) = self.repaint_mut() {
                    let taken = recorded::knob_track(shot.moments, shot.values, shot.tolerance);
                    shot.lay(repaint.keyframes_mut(), key, taken, rest);
                }
            }
            KeyframeParameter::Pin(key) => {
                let taken = recorded::knob_track(shot.moments, shot.values, shot.tolerance);
                shot.lay(self.pins.keyframes_mut(), key, taken, rest);
            }
            KeyframeParameter::Copies(key) => {
                if let Some(copies) = self.copies_mut() {
                    let taken = recorded::knob_track(shot.moments, shot.values, shot.tolerance);
                    shot.lay(copies.keyframes_mut(), key, taken, rest);
                }
            }
            KeyframeParameter::Simulation(key) => {
                if let Some(simulation) = self.simulation_mut() {
                    let taken = recorded::knob_track(shot.moments, shot.values, shot.tolerance);
                    shot.lay(simulation.keyframes_mut(), key, taken, rest);
                }
            }
            KeyframeParameter::Physics(key) => {
                if let Some(physics) = self.physics_mut() {
                    let taken = recorded::knob_track(shot.moments, shot.values, shot.tolerance);
                    shot.lay(physics.keyframes_mut(), key, taken, rest);
                }
            }
            KeyframeParameter::Instrument(key) => {
                if let Some(performance) = self.performance_mut() {
                    let taken = recorded::knob_track(shot.moments, shot.values, shot.tolerance);
                    shot.lay(performance.keyframes_mut(), key, taken, rest);
                }
            }
            KeyframeParameter::Outside(key) => {
                let taken = recorded::knob_track(shot.moments, shot.values, shot.tolerance);
                shot.lay(self.outside.keyframes_mut(), key, taken, rest);
            }
        }
    }
}

impl Shot<'_> {
    fn lay<K: Ord + Copy, V: KeyValue>(
        &self,
        knobs: &mut crate::model::keyframe::ParameterTracks<K, V>,
        key: K,
        taken: KeyframeTrack<V>,
        rest: Rest,
    ) {
        let nothing = KeyframeTrack::default();
        let known = knobs.track(key).unwrap_or(&nothing);
        let taken = self.laid_over(known, taken, rest);
        let taken = match rest {
            Rest::Dropped => recorded::without_idle_ends(taken),
            Rest::Kept => taken,
        };
        knobs.replace(key, taken);
    }

    /// Ключи дубля вместе с прежними, которых он не касался.
    fn laid_over<V: KeyValue>(
        &self,
        known: &KeyframeTrack<V>,
        taken: KeyframeTrack<V>,
        rest: Rest,
    ) -> KeyframeTrack<V> {
        let (Some(from), Some(to)) = (self.moments.first(), self.moments.last()) else {
            return taken;
        };
        let is_outside = |key: &&Keyframe<V>| key.at < *from || key.at > *to;
        let outside = known.keys().iter().filter(is_outside);
        let outside: Vec<_> = outside.filter(|_| rest == Rest::Kept).cloned().collect();
        let is_still = self.values.windows(2).all(|pair| pair[0] == pair[1]);
        if outside.is_empty() {
            return if is_still {
                KeyframeTrack::default()
            } else {
                taken
            };
        }
        let mut keys = taken.keys().to_vec();
        // Ручку держали на месте: стоять она обязана до конца дубля, а не ползти к старому ключу.
        if let [only] = keys.as_slice()
            && from != to
        {
            let end = Keyframe {
                at: *to,
                ..only.clone()
            };
            keys.push(end);
        }
        keys.extend(outside);
        keys.sort_by_key(|key| key.at);
        // Времена разные: прежние ключи взяты только вне отрезка.
        KeyframeTrack::from_keys(keys).unwrap_or(taken)
    }
}

impl Project {
    /// Кладёт дубль в клип: все ручки, которые вели рукой, одной правкой.
    pub(crate) fn record_clip_knobs(
        &mut self,
        clip: ClipId,
        takes: &[KnobTake],
        care: HandCare,
    ) -> Result<EditOutcome, ClipOpError> {
        let rate = self.settings().frame_rate();
        let frame = rate.frame_duration().ticks().max(1);
        let height = self.settings().frame_size().height() as f32;
        let radius = (care.smoothing.ticks() / frame).max(0) as usize;
        self.edit_animation(clip, |clip| {
            for take in takes {
                let parameter = take.parameter;
                if clip.parameter_at(parameter, clip.start()).is_none() {
                    return Err(KeyframeError::ParameterNotAnimated);
                }
                // Ключи встают на границы кадров проекта, как поставленные вручную.
                let start = clip.start().ticks();
                let on_frame = |local: Time| {
                    let at = rate.frame_start_at(Time::from_ticks(start + local.ticks()));
                    let local = at.ticks().saturating_sub(start);
                    Time::from_ticks(local.clamp(0, clip.duration().ticks()))
                };
                let moments = moments_of(take, frame, on_frame);
                let values: Vec<KnobValue> = moments
                    .iter()
                    .filter_map(|at| value_of(&take.samples, *at))
                    .collect();
                // Ведущая прибавит своё сама: в ключи идёт только то, что своё.
                let values = smoothed(&values, radius);
                let own: Option<Vec<KnobValue>> = moments
                    .iter()
                    .zip(values)
                    .map(|(at, shown)| {
                        clip.own_for_shown(parameter, shown, Time::from_ticks(start + at.ticks()))
                    })
                    .collect();
                let Some(values) = own else {
                    continue;
                };
                let way = if clip.is_in_pixels(parameter) {
                    height
                } else {
                    clip.slider_way(parameter)
                };
                let shot = Shot {
                    moments: &moments,
                    values: &values,
                    tolerance: (way * care.looseness).max(clip.invisible(parameter)),
                };
                clip.put_shot(parameter, &shot, Rest::Kept);
            }
            Ok(())
        })
    }
}

/// Кадры, на которых шёл дубль.
fn moments_of(take: &KnobTake, frame: i64, on_frame: impl Fn(Time) -> Time) -> Vec<Time> {
    let (Some((first, _)), Some((last, _))) = (take.samples.first(), take.samples.last()) else {
        return Vec::new();
    };
    let (from, to) = (on_frame(*first), on_frame(*last));
    let count = (to.ticks() - from.ticks()).max(0) / frame;
    // Каждый кадр ищется заново: у дробной частоты они чуть разной длины.
    let half = frame / 2;
    let mut moments: Vec<Time> = (0..=count)
        .map(|index| from.ticks() + index * frame)
        .map(|at| on_frame(Time::from_ticks(at + half)))
        .collect();
    moments[0] = from;
    moments.dedup();
    moments
}

/// Значение между двумя образцами.
fn value_of(samples: &[(Time, KnobValue)], at: Time) -> Option<KnobValue> {
    let next = samples.partition_point(|(moment, _)| *moment < at);
    let Some((after, value)) = samples.get(next) else {
        return samples.last().map(|(_, value)| value.clone());
    };
    let Some((before, from)) = next.checked_sub(1).map(|before| &samples[before]) else {
        return Some(value.clone());
    };
    let way = after.ticks() - before.ticks();
    let passed = at.ticks() - before.ticks();
    let share = if way > 0 {
        passed as f32 / way as f32
    } else {
        1.0
    };
    Some(from.blended(value, share))
}

/// Убирает дрожь: каждое значение — среднее соседей, ближние весят больше. К краям окно сужается,
/// поэтому дубль начинается и кончается ровно там, где была рука.
fn smoothed(values: &[KnobValue], radius: usize) -> Vec<KnobValue> {
    let last = values.len().saturating_sub(1);
    let around = |index: usize| {
        let reach = radius.min(index).min(last - index);
        let mut total = 0.0;
        let mut mean = values[index].clone();
        let from = index - reach;
        for (place, value) in values[from..=index + reach].iter().enumerate() {
            let weight = (reach + 1 - place.abs_diff(reach)) as f32;
            total += weight;
            mean = mean.blended(value, weight / total);
        }
        mean
    };
    (0..values.len()).map(around).collect()
}

#[cfg(test)]
#[path = "recording_tests.rs"]
mod tests;
