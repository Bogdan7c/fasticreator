//! Дорожка ключей, о значениях которой спрашивающий ничего не знает.
//!
//! У вида клипа, масок и титров значение ключа — число, а у ручки эффекта ещё и цвет, место в
//! кадре или вариант списка. Таймлайну и меню ключей важны время и плавность, поэтому они
//! работают с любой дорожкой одинаково.
use super::TimeShift;
use super::{
    Cycle, Easing, KeyValue, Keyframe, KeyframeError, KeyframeTrack, PathPoint, Repeat, RepeatWay,
};
use crate::model::time::Time;
use property::KnobValue;

/// Ключ для показа. `None` вместо значения — у него нет высоты: цвет не выше и не ниже другого.
pub type ShownKey = Keyframe<Option<f32>>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrackRef<'a> {
    Numbers(&'a KeyframeTrack),
    Knob(&'a KeyframeTrack<KnobValue>),
    Path(&'a KeyframeTrack<PathPoint>),
}

/// Что стало с ключами, неотличимыми от названного: с тем же значением и плавностью. Своего номера у ключа нет, и только по местам
/// таких же видно, мог ли на его время переехать другой.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Twins {
    /// На каком-то из прежних мест такого ключа больше нет.
    pub has_left: bool,
    /// Такой ключ стоит там, где прежде не стоял.
    pub has_arrived: bool,
}

fn twins<V: PartialEq>(now: &[Keyframe<V>], was: &[Keyframe<V>], at: Time) -> Option<Twins> {
    let named = was.iter().find(|key| key.at == at)?;
    let is_twin = |key: &&Keyframe<V>| key.value == named.value && key.easing == named.easing;
    // Ключи на дорожке идут по времени, и хватает одного прохода по обеим.
    let covers = |all: &[Keyframe<V>], part: &[Keyframe<V>]| {
        let mut places = all.iter().filter(is_twin).map(|key| key.at);
        let mut needed = part.iter().filter(is_twin).map(|key| key.at);
        needed.all(|at| places.any(|own| own == at))
    };
    Some(Twins {
        has_left: !covers(now, was),
        has_arrived: !covers(was, now),
    })
}

/// Одно и то же действие с дорожкой любого вида.
macro_rules! with_track {
    ($self:ident, $track:ident => $action:expr, $shown:ident) => {
        match $self {
            Self::Numbers($track) => {
                let $shown = |key: &Keyframe| shown(key, |value| Some(*value));
                $action
            }
            Self::Knob($track) => {
                let $shown = |key: &Keyframe<KnobValue>| shown(key, KnobValue::number);
                $action
            }
            Self::Path($track) => {
                let $shown = |key: &Keyframe<PathPoint>| shown(key, |_| None);
                $action
            }
        }
    };
}

fn shown<V>(key: &Keyframe<V>, height: impl Fn(&V) -> Option<f32>) -> ShownKey {
    Keyframe {
        at: key.at,
        value: height(&key.value),
        easing: key.easing,
    }
}

impl TrackRef<'_> {
    pub fn keys(self) -> Vec<ShownKey> {
        with_track!(self, track => track.keys().iter().map(show).collect(), show)
    }

    pub fn key_at(self, at: Time) -> Option<ShownKey> {
        with_track!(self, track => track.key_at(at).map(show), show)
    }

    /// Стоят ли ключи в те же мгновения.
    pub fn stands_as(self, other: TrackRef<'_>) -> bool {
        let times = |track: TrackRef<'_>| track.keys().into_iter().map(|key| key.at).collect();
        let [own, others]: [Vec<Time>; 2] = [times(self), times(other)];
        own == others
    }

    /// Один и тот же ли ключ стоит в миг `at` на обеих дорожках: значение и плавность совпадают.
    pub fn shares_key(self, other: TrackRef<'_>, at: Time) -> bool {
        match (self, other) {
            (Self::Numbers(own), TrackRef::Numbers(other)) => own
                .key_at(at)
                .is_some_and(|key| other.key_at(at) == Some(key)),
            (Self::Knob(own), TrackRef::Knob(other)) => own
                .key_at(at)
                .is_some_and(|key| other.key_at(at) == Some(key)),
            (Self::Path(own), TrackRef::Path(other)) => own
                .key_at(at)
                .is_some_and(|key| other.key_at(at) == Some(key)),
            _ => false,
        }
    }

    /// Двойники ключа, который стоял в миг `at` на дорожке `was`. `None` — там ключа не было или дорожки разного вида.
    pub fn twins_since(self, was: TrackRef<'_>, at: Time) -> Option<Twins> {
        match (self, was) {
            (Self::Numbers(now), TrackRef::Numbers(was)) => twins(now.keys(), was.keys(), at),
            (Self::Knob(now), TrackRef::Knob(was)) => twins(now.keys(), was.keys(), at),
            (Self::Path(now), TrackRef::Path(was)) => twins(now.keys(), was.keys(), at),
            _ => None,
        }
    }

    pub fn previous(self, at: Time) -> Option<ShownKey> {
        with_track!(self, track => track.previous(at).map(show), show)
    }

    pub fn next(self, at: Time) -> Option<ShownKey> {
        with_track!(self, track => track.next(at).map(show), show)
    }

    /// Отрезок между ключами, на который попадает момент `at`.
    pub fn segment_at(self, at: Time) -> Option<(ShownKey, ShownKey)> {
        with_track!(
            self,
            track => track.segment_at(at).map(|(from, to)| (show(from), show(to))),
            show
        )
    }

    pub fn cycle(self) -> Option<Cycle> {
        match self {
            Self::Numbers(track) => track.cycle(),
            Self::Knob(track) => track.cycle(),
            Self::Path(track) => track.cycle(),
        }
    }

    pub fn value_at(self, at: Time) -> Option<KnobValue> {
        match self {
            Self::Numbers(track) => track.evaluate(at).map(KnobValue::Number),
            Self::Knob(track) => track.evaluate(at),
            Self::Path(track) => track.evaluate(at).map(|point| point.place().into()),
        }
    }
}

/// Правка ключей, которой их значения безразличны.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TrackEdit<'a> {
    Remove(Time),
    /// Сдвинуть названные ключи разом.
    Shift {
        keys: &'a [Time],
        by: TimeShift,
    },
    Ease {
        at: Time,
        easing: Easing,
    },
    /// Что делать после последнего ключа.
    Repeat(Option<RepeatWay>),
    /// Убрать все ключи.
    Clear,
}

impl TrackEdit<'_> {
    pub(crate) fn apply<V: KeyValue>(
        self,
        track: &mut KeyframeTrack<V>,
    ) -> Result<(), KeyframeError> {
        match self {
            Self::Remove(at) => track.remove(at).map(|_| ()),
            Self::Shift { keys, by } => track.shift_keys(keys, by),
            Self::Ease { at, easing } => track.set_easing(at, easing),
            Self::Repeat(_) if !track.is_animated() => Err(KeyframeError::KeyNotFound),
            Self::Repeat(way) => {
                track.set_repeat(way.map(Repeat::whole));
                Ok(())
            }
            Self::Clear => {
                *track = KeyframeTrack::default();
                Ok(())
            }
        }
    }
}
