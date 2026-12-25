//! Дорожка ключей одной ручки и набор дорожек, который едет вместе со своим владельцем.
use super::{KeyframeError, Repeat, curve::Easing};
use crate::model::time::Time;
use property::{Knob, KnobKind, KnobValue};
use std::collections::BTreeMap;

/// Значение, которое бывает у ключа: число или то, что хранит ручка эффекта.
pub trait KeyValue: Clone + PartialEq {
    fn is_finite(&self) -> bool;

    /// Значение на пути от этого к `next`. То, что нельзя смешать, держится до следующего ключа.
    fn blended(&self, next: &Self, progress: f32) -> Self;

    /// Значения вокруг нового ключа, поставленного на пути от этого к `next`: этого, самого
    /// ключа и следующего. Ход от этого не меняется.
    fn divided(&self, next: &Self, progress: f32) -> [Self; 3] {
        [self.clone(), self.blended(next, progress), next.clone()]
    }

    /// Тот же ключ, когда ход идёт назад.
    fn turned(&self) -> Self {
        self.clone()
    }

    /// Общий ключ двух проходов, которые здесь встретились. `None` — между ними скачок.
    fn met(&self, next: &Self) -> Option<Self> {
        (self == next).then(|| self.clone())
    }

    /// Ближайшее значение, которое принимает `knob`. `None` — оно другого вида или не число.
    fn within(&self, knob: &Knob) -> Option<Self>;
}

impl KeyValue for f32 {
    fn is_finite(&self) -> bool {
        Self::is_finite(*self)
    }

    fn blended(&self, next: &Self, progress: f32) -> Self {
        self + (next - self) * progress
    }

    fn within(&self, knob: &Knob) -> Option<Self> {
        match knob.kind() {
            KnobKind::Number(number) if self.is_finite() => Some(number.accepted(*self)),
            _ => None,
        }
    }
}

impl KeyValue for KnobValue {
    fn is_finite(&self) -> bool {
        Self::is_finite(self)
    }

    fn blended(&self, next: &Self, progress: f32) -> Self {
        Self::blended(self, next, progress)
    }

    fn within(&self, knob: &Knob) -> Option<Self> {
        knob.accepted(self)
    }
}

/// На сколько сдвинуть ключи: вправо или влево.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TimeShift(i64);

impl TimeShift {
    pub const fn between(from: Time, to: Time) -> Self {
        Self(to.ticks().saturating_sub(from.ticks()))
    }

    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    pub const fn applied_to(self, at: Time) -> Time {
        Time::from_ticks(at.ticks().saturating_add(self.0))
    }

    /// Момент, который стоял на `at` до этого сдвига.
    pub const fn back_from(self, at: Time) -> Time {
        Time::from_ticks(at.ticks().saturating_sub(self.0))
    }

    pub const fn ticks(self) -> i64 {
        self.0
    }

    pub fn as_secs_f64(self) -> f64 {
        Time::from_ticks(self.0).as_secs_f64()
    }
}

/// Перестановка ключей на новое время.
pub(crate) struct Retime<'a> {
    pub moved: &'a dyn Fn(Time) -> Time,
    pub repeated: RepeatedKeys,
}

impl<'a> Retime<'a> {
    pub(crate) const fn all(moved: &'a dyn Fn(Time) -> Time) -> Self {
        Self {
            moved,
            repeated: RepeatedKeys::Move,
        }
    }
}

/// Что при этом делают ключи, которые повторяются до конца клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepeatedKeys {
    /// Едут вместе с остальными.
    Move,
    /// Держатся за начало клипа: его новую длину заполнит сам повтор.
    StayWithin(Time),
}

/// Один ключ. Время — от левого края клипа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe<V = f32> {
    pub at: Time,
    pub value: V,
    /// Как значение идёт отсюда к следующему ключу. У последнего ключа ни на что не влияет.
    pub easing: Easing,
}

/// Упорядоченные ключи одной ручки, не больше одного на момент.
///
/// До первого ключа держится его значение, после последнего — его. Пустая дорожка означает,
/// что ручка не анимирована и действует её постоянное значение.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyframeTrack<V = f32> {
    keys: Vec<Keyframe<V>>,
    /// Что идёт после последнего ключа. `None` — значение стоит.
    pub(super) repeat: Option<Repeat>,
}

impl<V> Default for KeyframeTrack<V> {
    fn default() -> Self {
        Self {
            keys: Vec::new(),
            repeat: None,
        }
    }
}

impl<V: KeyValue> KeyframeTrack<V> {
    /// Собирает дорожку, нормализует порядок и проверяет время, повторы и сами числа.
    pub fn from_keys(mut keys: Vec<Keyframe<V>>) -> Result<Self, KeyframeError> {
        keys.sort_by_key(|key| key.at.ticks());
        if keys.windows(2).any(|pair| pair[0].at == pair[1].at) {
            return Err(KeyframeError::PositionTaken);
        }
        if keys.iter().any(|key| key.at.is_negative()) {
            return Err(KeyframeError::NegativeTime);
        }
        if keys.iter().any(|key| !key.value.is_finite()) {
            return Err(KeyframeError::NotFiniteValue);
        }
        Ok(Self { keys, repeat: None })
    }

    pub fn keys(&self) -> &[Keyframe<V>] {
        &self.keys
    }

    /// Сами ключи под правку. Порядок времени обязан сохранить тот, кто правит.
    pub(super) fn keys_mut(&mut self) -> &mut [Keyframe<V>] {
        &mut self.keys
    }

    pub fn is_animated(&self) -> bool {
        !self.keys.is_empty()
    }

    fn position(&self, at: Time) -> Result<usize, usize> {
        self.keys
            .binary_search_by_key(&at.ticks(), |key| key.at.ticks())
    }

    /// Ключ ровно в этот момент.
    pub fn key_at(&self, at: Time) -> Option<&Keyframe<V>> {
        self.position(at).ok().map(|index| &self.keys[index])
    }

    pub fn previous(&self, at: Time) -> Option<&Keyframe<V>> {
        self.keys.iter().rev().find(|key| key.at < at)
    }

    pub fn next(&self, at: Time) -> Option<&Keyframe<V>> {
        self.keys.iter().find(|key| key.at > at)
    }

    /// Меняет значение ключа или ставит новый. Новый ключ не меняет хода соседей: отрезок,
    /// в который он встал, делится на две части той же формы.
    pub fn upsert(&mut self, at: Time, value: V) -> Result<(), KeyframeError> {
        if at.is_negative() {
            return Err(KeyframeError::NegativeTime);
        }
        if !value.is_finite() {
            return Err(KeyframeError::NotFiniteValue);
        }
        match self.position(at) {
            Ok(index) => self.keys[index].value = value,
            Err(index) => {
                let easing = self.divide_segment(index, at);
                self.keys.insert(index, Keyframe { at, value, easing });
            }
        }
        Ok(())
    }

    /// Делит отрезок перед ключом `next` в момент `at`: начало остаётся прежнему ключу,
    /// а продолжение отдаётся тому, который встанет на это место.
    fn divide_segment(&mut self, next: usize, at: Time) -> Easing {
        let Some(previous) = next.checked_sub(1) else {
            return Easing::default();
        };
        let Some(following) = self.keys.get(next) else {
            return Easing::default();
        };
        let start = &self.keys[previous];
        let (before, after) = start.easing.split(share(start, following, at));
        self.keys[previous].easing = before;
        after
    }

    /// Меняет ход от ключа `at` к следующему.
    pub fn set_easing(&mut self, at: Time, easing: Easing) -> Result<(), KeyframeError> {
        let index = self.position(at).map_err(|_| KeyframeError::KeyNotFound)?;
        self.keys[index].easing = easing;
        Ok(())
    }

    /// Отрезок между ключами, на который попадает момент `at`.
    pub fn segment_at(&self, at: Time) -> Option<(&Keyframe<V>, &Keyframe<V>)> {
        let mut pairs = self.keys.windows(2);
        let pair = pairs.find(|pair| (pair[0].at..pair[1].at).contains(&at))?;
        Some((&pair[0], &pair[1]))
    }

    pub fn remove(&mut self, at: Time) -> Result<Keyframe<V>, KeyframeError> {
        let index = self.position(at).map_err(|_| KeyframeError::KeyNotFound)?;
        let removed = self.keys.remove(index);
        self.set_repeat(self.repeat);
        Ok(removed)
    }

    /// Сдвигает названные ключи разом, вместе с плавностью. Место, занятое другим ключом,
    /// отклоняется, и ничего не меняется.
    pub(crate) fn shift_keys(
        &mut self,
        moved: &[Time],
        by: TimeShift,
    ) -> Result<(), KeyframeError> {
        let mut keys = self.keys.clone();
        for at in moved {
            let index = self.position(*at).map_err(|_| KeyframeError::KeyNotFound)?;
            keys[index].at = by.applied_to(*at);
        }
        let mut repeat = self.repeat;
        if let Some(repeat) = &mut repeat
            && moved.contains(&repeat.from)
        {
            repeat.from = by.applied_to(repeat.from);
        }
        *self = Self {
            repeat,
            ..Self::from_keys(keys)?
        };
        Ok(())
    }

    /// Ставит ключ там, где ручка и так проходит в момент `at`: на картинке ничего не меняется.
    /// `false` — ключ там уже стоит, или проходить нечему.
    pub fn mark(&mut self, at: Time) -> Result<bool, KeyframeError> {
        let Err(next) = self.position(at) else {
            return Ok(false);
        };
        let Some(value) = self.evaluate(at) else {
            return Ok(false);
        };
        let around = next.checked_sub(1).zip(self.keys.get(next));
        let divided = around.map(|(previous, following)| {
            let start = &self.keys[previous];
            let progress = start.easing.progress(share(start, following, at));
            let parts = start.value.divided(&following.value, progress as f32);
            (previous, parts)
        });
        match divided {
            Some((previous, [before, middle, after])) => {
                self.upsert(at, middle)?;
                self.keys[previous].value = before;
                self.keys[next + 1].value = after;
            }
            None => self.upsert(at, value)?,
        }
        Ok(true)
    }

    /// Ход самих ключей в момент `at`. `None` — ключей нет.
    ///
    /// Это ещё не значение ручки: его вместе с пределами даёт [`super::settled`]. Поэтому снаружи
    /// модели хода ключей не видно — иначе просмотр и экспорт могли бы разойтись.
    pub(in crate::model) fn evaluate(&self, at: Time) -> Option<V> {
        let at = self.cycle().map_or(at, |cycle| cycle.folded(at).0);
        let next = match self.position(at) {
            Ok(index) => return Some(self.keys[index].value.clone()),
            Err(index) => index,
        };
        let Some(previous) = next.checked_sub(1).map(|index| &self.keys[index]) else {
            return self.keys.first().map(|key| key.value.clone());
        };
        let Some(following) = self.keys.get(next) else {
            return Some(previous.value.clone());
        };
        let progress = previous.easing.progress(share(previous, following, at));
        Some(previous.value.blended(&following.value, progress as f32))
    }

    /// Дорожка отрезка `[start, end]` с нулём в `start`: видимый ход не меняется.
    pub(super) fn window(&self, start: Time, end: Time) -> Self {
        let Some(value) = self.evaluate(start) else {
            return self.clone();
        };
        let cycle = self.cycle();
        let mut cut = match cycle {
            // Начало прохода остаётся за разрезом: дальше ключи нужны свои.
            Some(cycle)
                if end > cycle.end() && self.keys.first().is_some_and(|key| key.at < start) =>
            {
                self.unrolled(cycle, start, end)
            }
            _ => self.clone(),
        };
        // Отрезок кончается раньше самого прохода: повторять уже нечего.
        if cycle.is_none_or(|cycle| end < cycle.end()) {
            cut.repeat = None;
        }
        for edge in [start, end] {
            let inside = cut.previous(edge).is_some() && cut.next(edge).is_some();
            if inside {
                // Время взято между двумя ключами, а значение посчитано по ним: отказа не бывает.
                let _ = cut.mark(edge);
            }
        }
        cut.keys.retain(|key| key.at >= start && key.at <= end);
        for key in &mut cut.keys {
            key.at = minus(key.at, start);
        }
        if let Some(repeat) = &mut cut.repeat {
            repeat.from = Time::from_ticks((repeat.from.ticks() - start.ticks()).max(0));
        }
        if cut.keys.is_empty() {
            // Весь отрезок лежит до первого ключа или после последнего: держится его значение.
            cut.keys.push(Keyframe {
                at: Time::ZERO,
                value,
                easing: Easing::default(),
            });
        }
        cut
    }

    /// Те же ключи с другими значениями. Не число оставляет прежнее значение.
    pub(crate) fn with_values(&self, value_of: impl Fn(&Keyframe<V>) -> V) -> Self {
        let mut changed = self.clone();
        for key in &mut changed.keys {
            let value = value_of(key);
            if value.is_finite() {
                key.value = value;
            }
        }
        changed
    }

    /// Тот же ход, но с ключами ещё и в моменты `other`.
    pub(crate) fn with_moments_of(&self, other: &Self) -> Self {
        let mut denser = self.clone();
        for key in &other.keys {
            // Момент взят у готового ключа, а значение посчитано по дорожке: отказа не бывает.
            let _ = denser.mark(key.at);
        }
        denser
    }

    /// Переставляет ключи на новое время. Порядок перестановка сохраняет.
    pub(super) fn validate_duration(&self, duration: Time) -> Result<(), KeyframeError> {
        // Ключи стоят по порядку: достаточно последнего.
        match self.keys.last() {
            Some(key) if key.at > duration => Err(KeyframeError::OutsideClip),
            _ => Ok(()),
        }
    }

    pub(super) fn retime(&mut self, retime: &Retime<'_>) {
        if let RepeatedKeys::StayWithin(length) = retime.repeated
            && self.cycle().is_some()
        {
            if self.keys.last().is_some_and(|key| key.at > length) {
                *self = self.window(Time::ZERO, length);
            }
            return;
        }
        let moved = retime.moved;
        if let Some(repeat) = &mut self.repeat {
            repeat.from = moved(repeat.from);
        }
        let mut retimed: Vec<Keyframe<V>> = Vec::with_capacity(self.keys.len());
        for mut key in self.keys.drain(..) {
            key.at = moved(key.at);
            // Слишком близкие ключи сошлись в одной точке: остаётся последний.
            retimed.pop_if(|last| last.at == key.at);
            retimed.push(key);
        }
        self.keys = retimed;
    }

    pub(super) fn shift_right(&mut self, amount: Time) {
        if let Some(repeat) = &mut self.repeat {
            repeat.from = Time::from_ticks(repeat.from.ticks().saturating_add(amount.ticks()));
        }
        for key in &mut self.keys {
            key.at = Time::from_ticks(key.at.ticks().saturating_add(amount.ticks()));
        }
    }
}

/// Доля отрезка между ключами, пройденная к моменту `at`.
fn share<V>(from: &Keyframe<V>, to: &Keyframe<V>, at: Time) -> f64 {
    let span = minus(to.at, from.at).ticks().max(1);
    minus(at, from.at).ticks() as f64 / span as f64
}

fn minus(later: Time, earlier: Time) -> Time {
    Time::from_ticks(later.ticks().saturating_sub(earlier.ticks()))
}

/// Дорожки ключей нескольких ручек одного владельца: вида клипа или эффекта.
/// Пустые дорожки не хранятся.
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterTracks<K: Ord, V = f32>(BTreeMap<K, KeyframeTrack<V>>);

impl<K: Ord, V> Default for ParameterTracks<K, V> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<K: Ord + Copy, V: KeyValue> ParameterTracks<K, V> {
    pub fn from_tracks(tracks: impl IntoIterator<Item = (K, KeyframeTrack<V>)>) -> Self {
        Self(
            tracks
                .into_iter()
                .filter(|(_, track)| track.is_animated())
                .collect(),
        )
    }

    /// `None` — ручка не анимирована.
    pub fn track(&self, parameter: K) -> Option<&KeyframeTrack<V>> {
        self.0.get(&parameter)
    }

    pub fn iter(&self) -> impl Iterator<Item = (K, &KeyframeTrack<V>)> {
        self.0.iter().map(|(parameter, track)| (*parameter, track))
    }

    pub fn is_animated(&self) -> bool {
        !self.0.is_empty()
    }

    /// Забывает дорожки всех ручек, кроме названных.
    pub(crate) fn retain(&mut self, keep: impl Fn(K) -> bool) {
        self.0.retain(|parameter, _| keep(*parameter));
    }

    pub(crate) fn upsert(&mut self, parameter: K, at: Time, value: V) -> Result<(), KeyframeError> {
        let mut track = self.0.get(&parameter).cloned().unwrap_or_default();
        track.upsert(at, value)?;
        self.0.insert(parameter, track);
        Ok(())
    }

    /// Ставит ручке готовую дорожку вместо прежней. Пустая снимает анимацию.
    pub(crate) fn replace(&mut self, parameter: K, track: KeyframeTrack<V>) {
        if track.is_animated() {
            self.0.insert(parameter, track);
        } else {
            self.0.remove(&parameter);
        }
    }

    /// Правка уже анимированной ручки. Опустевшая дорожка исчезает.
    pub(crate) fn change(
        &mut self,
        parameter: K,
        change: impl FnOnce(&mut KeyframeTrack<V>) -> Result<(), KeyframeError>,
    ) -> Result<(), KeyframeError> {
        let track = self
            .0
            .get_mut(&parameter)
            .ok_or(KeyframeError::KeyNotFound)?;
        change(track)?;
        if !track.is_animated() {
            self.0.remove(&parameter);
        }
        Ok(())
    }

    /// Каждый ключ принадлежит отрезку владельца.
    pub(crate) fn validate_duration(&self, duration: Time) -> Result<(), KeyframeError> {
        let mut tracks = self.0.values();
        tracks.try_for_each(|track| track.validate_duration(duration))
    }

    /// Набор для отрезка `[start, end]` с нулём в `start`.
    pub(crate) fn window(&self, start: Time, end: Time) -> Self {
        Self(
            self.0
                .iter()
                .map(|(parameter, track)| (*parameter, track.window(start, end)))
                .collect(),
        )
    }

    pub(crate) fn retime(&mut self, moved: &Retime<'_>) {
        for track in self.0.values_mut() {
            track.retime(moved);
        }
    }

    pub(crate) fn shift_right(&mut self, amount: Time) {
        for track in self.0.values_mut() {
            track.shift_right(amount);
        }
    }
}

impl<K: Ord + Copy> ParameterTracks<K> {
    /// Заменяет значения ключей их порядковыми номерами. Нужно ручке, у которой число — номер
    /// того, что хранится отдельно; ход между соседними ключами остаётся прежним.
    pub(crate) fn renumber(&mut self, parameter: K) {
        if let Some(track) = self.0.get_mut(&parameter) {
            for (index, key) in track.keys.iter_mut().enumerate() {
                key.value = index as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::keyframe::EasingPreset;

    fn secs(value: f64) -> Time {
        Time::try_from_secs_f64(value).expect("test time")
    }

    fn track(keys: &[(f64, f32, EasingPreset)]) -> KeyframeTrack {
        let mut track = KeyframeTrack::default();
        for (at, value, easing) in keys {
            track.upsert(secs(*at), *value).unwrap();
            track.set_easing(secs(*at), easing.easing()).unwrap();
        }
        track
    }

    fn near(actual: Option<f32>, expected: Option<f32>) -> bool {
        (actual.unwrap() - expected.unwrap()).abs() < 0.01
    }

    #[test]
    fn value_holds_before_the_first_key_and_after_the_last() {
        let track = track(&[
            (1.0, 20.0, EasingPreset::Linear),
            (3.0, 60.0, EasingPreset::Hold),
        ]);
        let shown = [0.0, 1.0, 2.0, 3.0, 9.0].map(|at| track.evaluate(secs(at)).unwrap());
        assert_eq!(shown, [20.0, 20.0, 40.0, 60.0, 60.0]);
        assert_eq!(KeyframeTrack::<f32>::default().evaluate(secs(1.0)), None);
        let segment = |at| track.segment_at(secs(at)).map(|(from, _)| from.at);
        assert_eq!(segment(0.5), None);
        assert_eq!(segment(1.0), Some(secs(1.0)));
        assert_eq!(segment(3.0), None, "после последнего ключа идти некуда");
    }

    #[test]
    fn each_key_decides_how_its_own_stretch_goes() {
        let track = track(&[
            (0.0, 0.0, EasingPreset::Hold),
            (1.0, 100.0, EasingPreset::SmoothStart),
            (2.0, 200.0, EasingPreset::Linear),
        ]);
        assert_eq!(track.evaluate(secs(0.9)), Some(0.0));
        assert_eq!(track.evaluate(secs(1.0)), Some(100.0));
        let early = track.evaluate(secs(1.2)).unwrap();
        assert!((100.0..115.0).contains(&early), "{early}");
    }

    /// Ключ посреди отрезка ставят, чтобы изменить одно место, а не весь ход.
    #[test]
    fn a_key_added_on_the_way_does_not_change_the_motion() {
        let before = track(&[
            (0.0, 0.0, EasingPreset::SmoothBoth),
            (4.0, 100.0, EasingPreset::SmoothBoth),
        ]);
        let mut after = before.clone();
        after
            .upsert(secs(1.3), before.evaluate(secs(1.3)).unwrap())
            .unwrap();
        assert_eq!(after.keys().len(), 3);
        for step in 0..=40 {
            let at = secs(f64::from(step) / 10.0);
            assert!(near(after.evaluate(at), before.evaluate(at)), "{at:?}");
        }
        // Повторная правка меняет значение и оставляет плавность.
        let easing = after.key_at(secs(1.3)).unwrap().easing;
        after.upsert(secs(1.3), 77.0).unwrap();
        let key = after.key_at(secs(1.3)).unwrap();
        assert_eq!(
            (after.keys().len(), key.value, key.easing),
            (3, 77.0, easing)
        );
    }

    #[test]
    fn a_cut_piece_moves_exactly_as_before() {
        let whole = track(&[
            (1.0, 0.0, EasingPreset::SmoothBoth),
            (3.0, 100.0, EasingPreset::Hold),
            (4.0, 30.0, EasingPreset::Linear),
        ]);
        for (start, end, keys) in [
            (0.0, 5.0, 3),
            (0.0, 2.2, 2),
            (2.2, 5.0, 3),
            (1.5, 2.5, 2),
            (3.2, 3.8, 2),
            (0.0, 0.5, 1),
            (4.5, 5.0, 1),
        ] {
            let piece = whole.window(secs(start), secs(end));
            assert_eq!(piece.keys().len(), keys, "{start}..{end}");
            for step in 0..20 {
                let inside = (end - start) * f64::from(step) / 20.0;
                assert!(
                    near(
                        piece.evaluate(secs(inside)),
                        whole.evaluate(secs(start + inside))
                    ),
                    "{start}..{end} {inside}"
                );
            }
        }
        let still = KeyframeTrack::<f32>::default().window(secs(1.0), secs(2.0));
        assert!(!still.is_animated(), "постоянная ручка не стала анимацией");
    }

    #[test]
    fn moving_keeps_the_easing_and_refuses_a_taken_place() {
        let mut track = track(&[
            (0.0, 10.0, EasingPreset::SmoothStart),
            (1.0, 20.0, EasingPreset::Linear),
        ]);
        let before = track.clone();
        assert_eq!(
            track.shift_keys(&[Time::ZERO], TimeShift::between(Time::ZERO, secs(1.0))),
            Err(KeyframeError::PositionTaken)
        );
        assert_eq!(track, before);
        track
            .shift_keys(&[Time::ZERO], TimeShift::between(Time::ZERO, secs(2.0)))
            .unwrap();
        let moved = track.keys()[1];
        assert_eq!((moved.at, moved.value), (secs(2.0), 10.0));
        assert_eq!(moved.easing.preset(), Some(EasingPreset::SmoothStart));
        assert_eq!(
            track.shift_keys(&[secs(9.0)], TimeShift::between(secs(9.0), secs(3.0))),
            Err(KeyframeError::KeyNotFound)
        );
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
