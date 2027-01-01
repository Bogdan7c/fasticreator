//! Путь клипа по кадру: ключи места вместе с формой линии между ними.
//!
//! Плавные точки держат свои усы сами: после каждой правки они пересчитаны по соседям. Правила:
//! - между двумя ключами путь прямой, пока его не согнули;
//! - между ключами с одним и тем же местом движения нет вовсе — «постоять» значит постоять;
//! - на развороте плавная точка не проскакивает дальше своего места.
use super::{
    Bend, KeyValue, KeyframeError, KeyframeTrack, PathPoint, TrackEdit, Whisker, path_point::Span,
};
use crate::model::{
    frame_place::Refit,
    inherit::{Inherit, Way, pick},
    mask::MaskVector,
    time::Time,
};
use std::collections::BTreeSet;

/// Насколько линия вправе измениться, чтобы ключ, поставленный на неё, остался плавным, а не
/// получил усы от разреза. В пикселях проекта.
const SAME_LINE: f32 = 0.05;
/// В скольких местах отрезка сравниваются две линии.
const PROBES: u8 = 8;
/// Доля расстояния до соседа, которую занимает ус на прямом участке: так точка кривой идёт ровно.
const REACH: f32 = 1.0 / 3.0;
/// Косинус угла, при котором усы ещё считаются одной прямой: дальше их развели нарочно.
const ALIGNED: f32 = -0.999;

/// Идёт ли второй ус за тем, который тянут.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtherWhisker {
    /// Остаётся на одной прямой, если стоял на ней.
    Follows,
    Stays,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MotionPath(KeyframeTrack<PathPoint>);

essence::essence! { struct MotionPath(own) }

impl Inherit for MotionPath {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        match way {
            Way::Look => pick(self, then, now),
            // Плавные точки держат усы по соседям, а соседи могли прийти от другого.
            Way::Edits => Self::new(self.0.inherited(&then.0, &now.0, way)),
        }
    }
}

impl MotionPath {
    /// Моменты, в которых точка появилась, ушла или поставлена иначе. Усы плавной точки следуют из соседей: их пересчитают, что
    /// бы ни сошлось, и записью они не считаются.
    pub(super) fn moments_since(&self, before: &Self) -> BTreeSet<Time> {
        let placed = |path: &Self| {
            path.0.with_values(|key| match key.value.bend {
                Bend::Smooth => key.value.without_whiskers(),
                Bend::Corner | Bend::Free => key.value,
            })
        };
        placed(self).moments_since(&placed(before))
    }

    /// Берёт у `now` точки в выбранные моменты. Усы плавных точек считают заново: соседи у них теперь другие.
    pub(super) fn take(&mut self, now: &Self, is_wanted: impl Fn(Time) -> bool) {
        self.0.take(&now.0, is_wanted);
        self.round();
    }

    /// Плавные точки пересчитываются: из файла приходят только места и усы, поставленные рукой.
    pub fn new(track: KeyframeTrack<PathPoint>) -> Self {
        let mut path = Self(track);
        path.round();
        path
    }

    pub const fn track(&self) -> &KeyframeTrack<PathPoint> {
        &self.0
    }

    pub fn is_animated(&self) -> bool {
        self.0.is_animated()
    }

    /// Линии между соседними ключами, по порядку.
    pub fn spans(&self) -> impl Iterator<Item = Span> + '_ {
        let pairs = self.0.keys().windows(2);
        pairs.map(|pair| Span::between(&pair[0].value, &pair[1].value))
    }

    /// Меняет место ключа или ставит новый. Ключ, который встал прямо на линию, её не меняет;
    /// уведённый в сторону проходит изгибом `bend`.
    pub(crate) fn upsert(
        &mut self,
        at: Time,
        place: MaskVector,
        bend: Bend,
    ) -> Result<(), KeyframeError> {
        let new = PathPoint::new(place, bend);
        // Проверка до первой правки: отказ не должен оставить путь наполовину изменённым.
        if !new.is_finite() {
            return Err(KeyframeError::NotFiniteValue);
        }
        if let Some(key) = self.0.key_at(at) {
            let moved = PathPoint { place, ..key.value };
            self.0.upsert(at, moved)?;
            self.round();
            return Ok(());
        }
        let is_on_line = self
            .0
            .evaluate(at)
            .is_some_and(|point| point.is_near(place));
        if is_on_line {
            return self.mark(at, bend);
        }
        let neighbours = [self.0.previous(at), self.0.next(at)].map(|key| key.copied());
        // Усы, поставленные рукой, доставали до прежнего соседа: разрез их укорачивает.
        self.0.mark(at)?;
        self.0.upsert(at, new)?;
        for key in neighbours.into_iter().flatten() {
            if key.value.bend != Bend::Free {
                self.0.upsert(key.at, key.value)?;
            }
        }
        self.round();
        Ok(())
    }

    /// Ставит ключ на саму линию. Она остаётся прежней.
    pub(crate) fn mark(&mut self, at: Time, bend: Bend) -> Result<(), KeyframeError> {
        if self.0.key_at(at).is_some() {
            return Ok(());
        }
        if self.0.segment_at(at).is_none() {
            // До первого ключа и после последнего клип стоит: новая точка — просто то же место.
            let place = self.0.evaluate(at).unwrap_or_default().place;
            self.0.upsert(at, PathPoint::new(place, bend))?;
            self.round();
            return Ok(());
        }
        let mut exact = self.clone();
        exact.0.mark(at)?;
        *self = exact.simplified(|at| self.0.key_at(at).map_or(bend, |key| key.value.bend));
        Ok(())
    }

    /// Та же линия, но там, где она совпадёт и без ручных усов, точка остаётся простой: изгибается
    /// как просит `wanted`.
    fn simplified(self, wanted: impl Fn(Time) -> Bend) -> Self {
        let mut simple = self.clone();
        for key in simple.0.keys_mut() {
            key.value.bend = wanted(key.at);
        }
        simple.round();
        if simple.looks_like(&self) {
            return simple;
        }
        // Ус, который теперь встал бы иначе, закрепляется: следующая правка его не тронет.
        let mut exact = self;
        for (key, simple) in exact.0.keys_mut().iter_mut().zip(simple.0.keys()) {
            let moved = Whisker::BOTH.into_iter().any(|side| {
                let (own, other) = (key.value.whisker(side), simple.value.whisker(side));
                own.minus(other).length() > SAME_LINE
            });
            if key.value.bend == Bend::Smooth && moved {
                key.value.bend = Bend::Free;
            }
        }
        exact
    }

    /// Правка ключей, которой их значения безразличны.
    pub(crate) fn edit(&mut self, edit: TrackEdit) -> Result<(), KeyframeError> {
        edit.apply(&mut self.0)?;
        self.round();
        Ok(())
    }

    /// Меняет изгиб в ключе `at`.
    pub(crate) fn bend_at(&mut self, at: Time, bend: Bend) -> Result<(), KeyframeError> {
        let key = self.0.key_at(at).ok_or(KeyframeError::KeyNotFound)?;
        let mut point = PathPoint { bend, ..key.value };
        if bend == Bend::Corner {
            point = point.without_whiskers();
        }
        self.0.upsert(at, point)?;
        self.round();
        Ok(())
    }

    /// Ведёт ус ключа `at` в точку `tip`, считая от самого ключа.
    pub(crate) fn pull(
        &mut self,
        at: Time,
        side: Whisker,
        tip: MaskVector,
        other: OtherWhisker,
    ) -> Result<(), KeyframeError> {
        let key = self.0.key_at(at).ok_or(KeyframeError::KeyNotFound)?;
        let mut point = key.value;
        let (before, opposite) = (point.whisker(side), point.whisker(side.other()));
        let sizes = before.length() * opposite.length();
        let is_aligned = sizes > 0.0 && before.dot(opposite) / sizes <= ALIGNED;
        *point.whisker_mut(side) = tip;
        if other == OtherWhisker::Follows && is_aligned && tip.length() > 0.0 {
            let turned = tip.times(-opposite.length() / tip.length());
            *point.whisker_mut(side.other()) = turned;
        }
        point.bend = Bend::Free;
        self.0.upsert(at, point)?;
        self.round();
        Ok(())
    }

    /// Сдвигает весь путь, не меняя ни формы, ни скорости.
    pub(crate) fn shift(&mut self, by: MaskVector) {
        for key in self.0.keys_mut() {
            key.value.place = key.value.place.plus(by);
        }
    }

    /// Переносит весь путь в другой кадр: форма прежняя, размер другой.
    pub(crate) fn refit(&mut self, refit: Refit) {
        for key in self.0.keys_mut() {
            let point = &mut key.value;
            point.place = refit.point(point.place);
            point.arriving = point.arriving.times(refit.growth);
            point.leaving = point.leaving.times(refit.growth);
        }
    }

    /// Расставляет средние ключи так, чтобы скорость по всему пути была одна. Места, форма и оба
    /// крайних ключа остаются.
    pub(crate) fn even_out(&mut self) {
        let lengths: Vec<f32> = self.spans().map(|span| span.length()).collect();
        let whole: f32 = lengths.iter().sum();
        let (Some(first), Some(last)) = (self.0.keys().first(), self.0.keys().last()) else {
            return;
        };
        let (start, length) = (first.at.ticks(), last.at.ticks() - first.at.ticks());
        if whole <= 0.0 {
            return;
        }
        let mut passed = 0.0;
        let mut previous = start;
        let inner = lengths.len().saturating_sub(1);
        let keys = self.0.keys_mut().iter_mut().skip(1).take(inner);
        for (index, (key, part)) in keys.zip(&lengths).enumerate() {
            passed += part;
            let wanted = start + (length as f64 * f64::from(passed / whole)).round() as i64;
            // Ключи с одним местом не сливаются: между ними остаётся хотя бы тик.
            let left = (inner - index) as i64;
            let at = wanted.clamp(previous + 1, start + length - left);
            key.at = Time::from_ticks(at);
            previous = at;
        }
        for key in self.0.keys_mut() {
            key.easing = Default::default();
        }
    }

    /// Путь отрезка `[start, end]` с нулём в `start`: линия и ход по ней прежние.
    pub(super) fn window(&self, start: Time, end: Time) -> Self {
        let cut = Self(self.0.window(start, end));
        let bends: Vec<_> = cut
            .0
            .keys()
            .iter()
            .map(|key| (key.at, key.value.bend))
            .collect();
        let own = |at| {
            let known = bends.iter().find(|(known, _)| *known == at);
            known.map_or(Bend::default(), |(_, bend)| *bend)
        };
        cut.simplified(own)
    }

    pub(super) fn track_mut(&mut self) -> &mut KeyframeTrack<PathPoint> {
        &mut self.0
    }

    fn looks_like(&self, other: &Self) -> bool {
        let is_close = |(own, other): (Span, Span)| {
            (0..=PROBES).all(|probe| {
                let at = f32::from(probe) / f32::from(PROBES);
                own.at_share(at).minus(other.at_share(at)).length() < SAME_LINE
            })
        };
        self.spans().zip(other.spans()).all(is_close)
    }

    /// Ставит усы плавных точек по соседям.
    fn round(&mut self) {
        let keys = self.0.keys_mut();
        let places: Vec<MaskVector> = keys.iter().map(|key| key.value.place).collect();
        let last = keys.len().saturating_sub(1);
        for index in 0..keys.len() {
            let point = &mut keys[index].value;
            if point.bend != Bend::Smooth {
                continue;
            }
            *point = point.without_whiskers();
            if index == 0 || index == last {
                continue;
            }
            let (from, to) = (
                places[index].minus(places[index - 1]),
                places[index + 1].minus(places[index]),
            );
            let (before, after) = (from.length(), to.length());
            // Рядом стоит та же точка: здесь клип ждёт, и ус увёл бы его с места.
            if point.is_near(places[index - 1]) || point.is_near(places[index + 1]) {
                continue;
            }
            // Средний из двух ходов. На прямой его длина — единица, на развороте — ноль: сам
            // разворот поэтому острый, и дальше своего места клип не уезжает.
            let way = from.times(0.5 / before).plus(to.times(0.5 / after));
            point.arriving = way.times(-before * REACH);
            point.leaving = way.times(after * REACH);
        }
        self.round_ends(&places);
    }

    /// Крайние точки смотрят на ус соседа: дуга начинается плавно, а не прямым куском.
    fn round_ends(&mut self, places: &[MaskVector]) {
        let last = places.len().saturating_sub(1);
        if last < 2 {
            return;
        }
        for (end, near, side) in [
            (0, 1, Whisker::Leaving),
            (last, last - 1, Whisker::Arriving),
        ] {
            let keys = self.0.keys_mut();
            let neighbour = keys[near].value;
            let tip = neighbour.whisker(side.other());
            let point = &mut keys[end].value;
            let is_waiting = point.is_near(neighbour.place);
            if point.bend == Bend::Smooth && !is_waiting && tip.length() > 0.0 {
                let toward = neighbour.place.plus(tip).minus(point.place);
                *point.whisker_mut(side) = toward.times(0.5);
            }
        }
    }
}

impl crate::model::weight::Weight for MotionPath {
    fn heap(&self) -> usize {
        self.0.heap()
    }
}

/// Точка пути — одни числа.
impl crate::model::weight::Weight for PathPoint {
    fn heap(&self) -> usize {
        crate::model::weight::is_plain(self);
        0
    }
}

#[cfg(test)]
#[path = "path_tests.rs"]
mod tests;
