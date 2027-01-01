//! Всё, что движет ручки одного владельца: дорожки ключей и связи с другими ручками.
//!
//! Набор лежит у самого владельца — вида клипа, эффекта, маски, титра — и ездит вместе с ним:
//! копируется, режется и исчезает.
use super::{KeyValue, KeyframeError, KeyframeTrack, Retime, settled};
use crate::model::{
    difference::{Detail, Property},
    inherit::{Inherit, Way, pick, pick_each},
    lead::Lead,
    time::Time,
    wanted::Wanted,
};
use property::{Id, Knob};
use std::collections::{BTreeMap, BTreeSet};

/// Пустые дорожки не хранятся.
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterTracks<K: Ord, V = f32> {
    tracks: BTreeMap<K, KeyframeTrack<V>>,
    /// Кто ведёт ручку вместо её ключей или поверх них.
    leads: BTreeMap<K, Lead>,
}

essence::essence! {
    struct ParameterTracks<K: Ord, V> { tracks, leads }
}

impl<K: Ord + Copy, V: PartialEq> ParameterTracks<K, V> {
    /// Кривые, у которых другие ключи или другая ведущая. `id` — имя ручки. Подробно названы сами ключи, если строение
    /// кривой прежнее.
    pub(in crate::model) fn curves_since(
        &self,
        before: &Self,
        detail: Detail,
        id: impl Fn(K) -> Id,
    ) -> Vec<Property> {
        let sides = [self, before];
        let tracks = sides.into_iter().flat_map(|side| side.tracks.keys());
        let leads = sides.into_iter().flat_map(|side| side.leads.keys());
        let knobs: BTreeSet<K> = tracks.chain(leads).copied().collect();
        let mut changed = Vec::new();
        for knob in knobs {
            let [now, was] = sides.map(|side| side.tracks.get(&knob));
            let is_led_alike = self.leads.get(&knob) == before.leads.get(&knob);
            if now == was && is_led_alike {
                continue;
            }
            match (detail, now.zip(was)) {
                (Detail::Writes, Some((now, was))) if is_led_alike && now.is_built_like(was) => {
                    let moments = now.moments_since(was).into_iter();
                    changed.extend(moments.map(|at| Property::Key("", id(knob), at)));
                }
                _ => changed.push(Property::Keys(id(knob))),
            }
        }
        changed
    }
}

impl<K: Ord + Copy, V: Clone + PartialEq> ParameterTracks<K, V> {
    /// Берёт у `now` выбранные кривые: целиком, вместе с ведущей, или отдельные ключи.
    pub(in crate::model) fn take(&mut self, now: &Self, id: impl Fn(K) -> Id, wanted: Wanted<'_>) {
        let tracks = self.tracks.keys().chain(now.tracks.keys());
        let leads = self.leads.keys().chain(now.leads.keys());
        let knobs: BTreeSet<K> = tracks.chain(leads).copied().collect();
        for knob in knobs {
            let name = id(knob);
            if wanted.has(Property::Keys(name)) {
                put_entry(&mut self.tracks, &now.tracks, knob);
                put_entry(&mut self.leads, &now.leads, knob);
            } else if let Some((own, now)) = self.tracks.get_mut(&knob).zip(now.tracks.get(&knob)) {
                own.take(now, |at| wanted.has(Property::Key("", name, at)));
            }
        }
        // Из кривой могли взять одни убранные ключи: пустых дорожек не хранят.
        self.tracks.retain(|_, track| !track.is_empty());
    }
}

/// Запись под этим ключом становится такой же, как в `now`. Там её нет — не станет и здесь.
fn put_entry<K: Ord, T: Clone>(own: &mut BTreeMap<K, T>, now: &BTreeMap<K, T>, key: K) {
    match now.get(&key) {
        Some(entry) => own.insert(key, entry.clone()),
        None => own.remove(&key),
    };
}

impl<K: Ord, V> Default for ParameterTracks<K, V> {
    fn default() -> Self {
        Self {
            tracks: BTreeMap::new(),
            leads: BTreeMap::new(),
        }
    }
}

impl<K: Ord + Clone, V: Clone + PartialEq> Inherit for ParameterTracks<K, V> {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        Self {
            tracks: match way {
                Way::Look => pick_each(&self.tracks, &then.tracks, &now.tracks),
                Way::Edits => merge_tracks([&self.tracks, &then.tracks, &now.tracks]),
            },
            leads: pick_each(&self.leads, &then.leads, &now.leads),
        }
    }
}

type Tracks<K, V> = BTreeMap<K, KeyframeTrack<V>>;

/// Кривые двух правок: `[один, было, другой]`.
fn merge_tracks<K: Ord + Clone, V: Clone + PartialEq>(sides: [&Tracks<K, V>; 3]) -> Tracks<K, V> {
    let knobs: BTreeSet<&K> = sides.iter().flat_map(|tracks| tracks.keys()).collect();
    let merged = knobs.into_iter().filter_map(|knob| {
        let track = match sides.map(|tracks| tracks.get(knob)) {
            [Some(own), Some(then), Some(now)] => Some(own.inherited(then, now, Way::Edits)),
            // Кривую завёл или убрал один из двоих.
            [own, then, now] => pick(&own, &then, &now).cloned(),
        };
        Some((knob.clone(), track?))
    });
    merged.collect()
}

impl<K: Ord + Copy, V: KeyValue> ParameterTracks<K, V> {
    pub fn from_tracks(tracks: impl IntoIterator<Item = (K, KeyframeTrack<V>)>) -> Self {
        Self::default().with_tracks(tracks)
    }

    /// Те же связи с другими дорожками.
    #[must_use]
    pub fn with_tracks(self, tracks: impl IntoIterator<Item = (K, KeyframeTrack<V>)>) -> Self {
        let tracks = tracks.into_iter().filter(|(_, track)| track.is_animated());
        Self {
            tracks: tracks.collect(),
            ..self
        }
    }

    /// `None` — у ручки нет ключей.
    pub fn track(&self, parameter: K) -> Option<&KeyframeTrack<V>> {
        self.tracks.get(&parameter)
    }

    pub fn iter(&self) -> impl Iterator<Item = (K, &KeyframeTrack<V>)> {
        let tracks = self.tracks.iter();
        tracks.map(|(parameter, track)| (*parameter, track))
    }

    pub fn is_animated(&self) -> bool {
        !self.tracks.is_empty()
    }

    /// Меняется ли хоть одна ручка со временем: от ключей или потому, что её ведёт другая.
    pub fn changes_over_time(&self) -> bool {
        self.is_animated() || !self.leads.is_empty()
    }

    /// Ручки, у которых постоянное значение решает не всё.
    pub fn moving(&self) -> impl Iterator<Item = K> {
        let moving: BTreeSet<K> = self
            .tracks
            .keys()
            .chain(self.leads.keys())
            .copied()
            .collect();
        moving.into_iter()
    }

    /// Значение ручки `parameter` в момент `at` от начала клипа. `own` действует, пока ключей нет.
    pub fn settle(&self, parameter: K, knob: &Knob, own: &V, at: Time) -> V {
        let keys = self.tracks.get(&parameter);
        settled(knob, own, keys, self.leads.get(&parameter), at)
    }

    pub fn lead(&self, parameter: K) -> Option<&Lead> {
        self.leads.get(&parameter)
    }

    pub fn leads(&self) -> impl Iterator<Item = (K, &Lead)> {
        self.leads
            .iter()
            .map(|(parameter, lead)| (*parameter, lead))
    }

    pub(crate) fn lead_mut(&mut self, parameter: K) -> Option<&mut Lead> {
        self.leads.get_mut(&parameter)
    }

    /// Те же ключи с такими ведущими: ими собирают движение ручек из описания.
    #[must_use]
    pub fn led_by(mut self, leads: impl IntoIterator<Item = (K, Lead)>) -> Self {
        self.leads.extend(leads);
        self
    }

    pub(crate) fn set_lead(&mut self, parameter: K, lead: Option<Lead>) {
        match lead {
            Some(lead) => self.leads.insert(parameter, lead),
            None => self.leads.remove(&parameter),
        };
    }

    /// Забывает ключи и связи всех ручек, кроме названных.
    pub(crate) fn retain(&mut self, keep: impl Fn(K) -> bool) {
        self.tracks.retain(|parameter, _| keep(*parameter));
        self.leads.retain(|parameter, _| keep(*parameter));
    }

    pub(crate) fn upsert(&mut self, parameter: K, at: Time, value: V) -> Result<(), KeyframeError> {
        let mut track = self.tracks.get(&parameter).cloned().unwrap_or_default();
        track.upsert(at, value)?;
        self.tracks.insert(parameter, track);
        Ok(())
    }

    /// Ставит ручке готовую дорожку вместо прежней. Пустая снимает анимацию.
    pub(crate) fn replace(&mut self, parameter: K, track: KeyframeTrack<V>) {
        if track.is_animated() {
            self.tracks.insert(parameter, track);
        } else {
            self.tracks.remove(&parameter);
        }
    }

    /// Правка уже анимированной ручки. Опустевшая дорожка исчезает.
    pub(crate) fn change(
        &mut self,
        parameter: K,
        change: impl FnOnce(&mut KeyframeTrack<V>) -> Result<(), KeyframeError>,
    ) -> Result<(), KeyframeError> {
        let track = self
            .tracks
            .get_mut(&parameter)
            .ok_or(KeyframeError::KeyNotFound)?;
        change(track)?;
        if !track.is_animated() {
            self.tracks.remove(&parameter);
        }
        Ok(())
    }

    /// Каждый ключ принадлежит отрезку владельца.
    pub(crate) fn validate_duration(&self, duration: Time) -> Result<(), KeyframeError> {
        let mut tracks = self.tracks.values();
        tracks.try_for_each(|track| track.validate_duration(duration))
    }

    /// Набор для отрезка `[start, end]` с нулём в `start`. Связи остаются: они идут по часам
    /// монтажа, а не клипа.
    pub(crate) fn window(&self, start: Time, end: Time) -> Self {
        let tracks = self.tracks.iter();
        Self {
            tracks: tracks
                .map(|(parameter, track)| (*parameter, track.window(start, end)))
                .collect(),
            leads: self.leads.clone(),
        }
    }

    pub(crate) fn retime(&mut self, moved: &Retime<'_>) {
        for track in self.tracks.values_mut() {
            track.retime(moved);
        }
    }

    pub(crate) fn shift_right(&mut self, amount: Time) {
        for track in self.tracks.values_mut() {
            track.shift_right(amount);
        }
    }
}

impl<K: Ord + Copy> ParameterTracks<K> {
    /// Заменяет значения ключей их порядковыми номерами. Нужно ручке, у которой число — номер
    /// того, что хранится отдельно; ход между соседними ключами остаётся прежним.
    pub(crate) fn renumber(&mut self, parameter: K) {
        if let Some(track) = self.tracks.get_mut(&parameter) {
            for (index, key) in track.keys_mut().iter_mut().enumerate() {
                key.value = index as f32;
            }
        }
    }
}

impl<K: Ord, V: crate::model::weight::Weight> crate::model::weight::Weight
    for ParameterTracks<K, V>
{
    fn heap(&self) -> usize {
        let Self { tracks, leads } = self;
        tracks.heap() + leads.heap()
    }

    fn note_shared(&self, found: &mut Vec<crate::model::weight::SharedPart>) {
        self.leads.note_shared(found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::keyframe::{EasingPreset, Keyframe};

    fn secs(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    fn track(keys: &[(f64, f32, EasingPreset)]) -> KeyframeTrack {
        let keys = keys.iter().map(|(at, value, easing)| Keyframe {
            at: secs(*at),
            value: *value,
            easing: easing.easing(),
        });
        KeyframeTrack::from_keys(keys.collect()).unwrap()
    }

    #[test]
    fn last_key_of_a_parameter_takes_its_track_away() {
        let mut tracks = ParameterTracks::default();
        tracks.upsert("a", Time::ZERO, 1.0).unwrap();
        assert!(tracks.is_animated());
        let refused = tracks.change("b", |track| track.remove(Time::ZERO).map(drop));
        assert_eq!(refused, Err(KeyframeError::KeyNotFound));
        tracks
            .change("a", |track| track.remove(Time::ZERO).map(drop))
            .unwrap();
        assert!(!tracks.is_animated());
        assert!(tracks.upsert("a", secs(-1.0), 1.0).is_err());
        assert!(!tracks.is_animated(), "отказ не оставляет пустой дорожки");
    }

    #[test]
    fn retimed_keys_stand_where_they_were_told_to() {
        let mut keys = ParameterTracks::from_tracks([(
            "a",
            track(&[
                (0.0, 0.0, EasingPreset::SmoothBoth),
                (2.0, 50.0, EasingPreset::Linear),
                (4.0, 100.0, EasingPreset::Linear),
            ]),
        )]);
        keys.retime(&Retime::all(&|at| Time::from_ticks(at.ticks() / 4)));
        let track = keys.track("a").unwrap();
        let times: Vec<_> = track.keys().iter().map(|key| key.at).collect();
        assert_eq!(times, [Time::ZERO, secs(0.5), secs(1.0)]);
        assert!(keys.validate_duration(secs(1.0)).is_ok());
        assert_eq!(
            keys.validate_duration(secs(0.9)),
            Err(KeyframeError::OutsideClip)
        );
    }
}
