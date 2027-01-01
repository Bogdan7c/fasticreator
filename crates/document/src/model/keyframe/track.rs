//! Дорожка ключей одной ручки и набор дорожек, который едет вместе со своим владельцем.
use super::{
    KeyframeError, Repeat,
    curve::{Easing, EasingPreset},
};
use crate::model::{
    inherit::{Inherit, Way, pick, pick_each},
    time::Time,
};
use property::{Knob, KnobKind, KnobValue};
use std::collections::{BTreeMap, BTreeSet};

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

    /// То же значение, каким его хранит любая ручка: на этом языке говорят связи между ручками.
    fn as_knob(&self) -> KnobValue;

    /// Обратно. `None` — значение другого вида.
    fn from_knob(value: &KnobValue) -> Option<Self>;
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

    fn as_knob(&self) -> KnobValue {
        KnobValue::Number(*self)
    }

    fn from_knob(value: &KnobValue) -> Option<Self> {
        value.number()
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

    fn as_knob(&self) -> KnobValue {
        self.clone()
    }

    fn from_knob(value: &KnobValue) -> Option<Self> {
        Some(value.clone())
    }
}

/// На сколько сдвинуть ключи: вправо или влево.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TimeShift(i64);

essence::essence! { struct TimeShift(own) }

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

essence::essence! {
    struct Keyframe<V> { at, value, easing }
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

essence::essence! {
    struct KeyframeTrack<V> { keys, repeat }
}

/// Ключи двух правок одной кривой, по одному на момент: перенесённый ключ занимает и старое своё место, и новое. Кривую, у
/// которой сменили строение, целиком берут у того, кто его сменил.
impl<V: Clone + PartialEq> Inherit for KeyframeTrack<V> {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        let sides = [self, then, now];
        let is_kept = sides.iter().all(|track| track.is_built_like(then));
        if way == Way::Look || !is_kept {
            return pick(self, then, now);
        }
        let [own, was, others] = sides.map(|track| -> BTreeMap<Time, &Keyframe<V>> {
            track.keys.iter().map(|key| (key.at, key)).collect()
        });
        let keys = pick_each(&own, &was, &others);
        Self {
            keys: keys.into_values().cloned().collect(),
            repeat: then.repeat,
        }
    }
}

impl<V: PartialEq> KeyframeTrack<V> {
    /// Моменты, в которых ключ появился, ушёл или стал другим.
    pub(super) fn moments_since(&self, before: &Self) -> BTreeSet<Time> {
        let apart = |one: &Self, other: &Self| -> Vec<Time> {
            let changed = one.keys.iter().filter(|key| !other.keys.contains(key));
            changed.map(|key| key.at).collect()
        };
        let mut moments = apart(self, before);
        moments.extend(apart(before, self));
        moments.into_iter().collect()
    }
}

impl<V: Clone + PartialEq> KeyframeTrack<V> {
    /// Берёт у `now` ключи в выбранные моменты. Ключа в этот момент там нет — не станет и здесь.
    ///
    /// Последний ключ при этом остаётся: анимация без ключей — уже другая анимация, и об этом просят прямо.
    pub(super) fn take(&mut self, now: &Self, is_wanted: impl Fn(Time) -> bool) {
        let before = self.keys.clone();
        let moments = now.moments_since(self);
        for at in moments.into_iter().filter(|at| is_wanted(*at)) {
            self.keys.retain(|key| key.at != at);
            let fresh = now.keys.iter().filter(|key| key.at == at);
            self.keys.extend(fresh.cloned());
        }
        self.keys.sort_by_key(|key| key.at);
        if self.keys.is_empty() && !now.keys.is_empty() {
            self.keys = before;
        }
    }
}

impl<V> KeyframeTrack<V> {
    /// То же ли у кривых строение: обе есть и дальше последнего ключа идут одинаково.
    pub(super) fn is_built_like(&self, other: &Self) -> bool {
        self.repeat == other.repeat && self.keys.is_empty() == other.keys.is_empty()
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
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

    /// Где значение идёт не по прямой: от ключа до следующего, а у повтора — без конца. Между остальными ключами ход видно
    /// по ним самим.
    pub fn bends(&self) -> impl Iterator<Item = (Time, Option<Time>)> {
        let pairs = self.keys.windows(2);
        let bent = pairs.filter(|pair| pair[0].easing.preset() != Some(EasingPreset::Linear));
        let repeats = self.repeat.and(self.keys.last());
        bent.map(|pair| (pair[0].at, Some(pair[1].at)))
            .chain(repeats.map(|last| (last.at, None)))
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
    pub(crate) fn set_easing(&mut self, at: Time, easing: Easing) -> Result<(), KeyframeError> {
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

    pub(crate) fn remove(&mut self, at: Time) -> Result<Keyframe<V>, KeyframeError> {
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
    pub(crate) fn mark(&mut self, at: Time) -> Result<bool, KeyframeError> {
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

impl<V: crate::model::weight::Weight> crate::model::weight::Weight for KeyframeTrack<V> {
    fn heap(&self) -> usize {
        self.keys.heap()
    }
}

impl<V: crate::model::weight::Weight> crate::model::weight::Weight for Keyframe<V> {
    fn heap(&self) -> usize {
        self.value.heap()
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
}
