//! Ключи отрезанной части клипа.
//!
//! Снежинка в кадре вылетела три секунды назад, и ветер в ту минуту был другой. Если начало клипа отрезать вместе
//! с ключами ветра, снег на экране прыгнул бы на новые места, хотя человек трогал только границу.
use crate::model::weight::weighs;
use crate::model::{
    keyframe::{KeyframeTrack, KnobKeyframes, Retime},
    time::Time,
};

/// Ключи клипа, какими они были до одного из разрезов.
#[derive(Debug, Clone, PartialEq)]
pub struct PastSpan {
    pub keyframes: KnobKeyframes,
    /// На сколько тогдашнее начало клипа раньше нынешнего.
    pub before: Time,
}

essence::essence! {
    struct PastSpan { keyframes, before }
}

/// Отрезанные части, от самой старой к последней.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PastKeys(Vec<PastSpan>);

essence::essence! { struct PastKeys(own) }

impl PastKeys {
    pub fn restored(spans: impl IntoIterator<Item = PastSpan>) -> Self {
        let mut spans: Vec<_> = spans
            .into_iter()
            .filter(|span| span.before > Time::ZERO)
            .collect();
        spans.sort_by_key(|span| std::cmp::Reverse(span.before));
        Self(spans)
    }

    pub fn spans(&self) -> &[PastSpan] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Чьи ключи действуют в момент `at` от начала клипа и какой это момент по их часам. `None` — нынешние.
    pub(super) fn keys_at(&self, at: Time) -> Option<(&KnobKeyframes, Time)> {
        if !at.is_negative() {
            return None;
        }
        let own =
            |span: &PastSpan| Time::from_ticks(at.ticks().saturating_add(span.before.ticks()));
        // Ближний разрез знает последнюю часть, а до начала самой старой держится её первое значение.
        let mut nearest = self.0.iter().rev();
        let span = nearest.find(|span| !own(span).is_negative());
        let span = span.or_else(|| self.0.first())?;
        Some((&span.keyframes, own(span)))
    }

    /// От клипа с ключами `keyframes` отрезали начало длиной `cut`.
    pub(super) fn cut(&mut self, keyframes: &KnobKeyframes, cut: Time) {
        if cut <= Time::ZERO {
            return;
        }
        for span in &mut self.0 {
            span.before = Time::from_ticks(span.before.ticks().saturating_add(cut.ticks()));
        }
        // Пока ничего не двигалось, помнить нечего.
        if keyframes.is_animated() || !self.0.is_empty() {
            self.0.push(PastSpan {
                keyframes: keyframes.clone(),
                before: cut,
            });
        }
    }

    /// Клип пошёл с другой скоростью: каждый ключ остаётся на своём кадре. `moved` переводит время от начала
    /// клипа, в том числе до него.
    pub(super) fn retime(&mut self, moved: &dyn Fn(Time) -> Time) {
        for span in &mut self.0 {
            let was = span.before.ticks();
            let start = moved(Time::from_ticks(-was)).ticks();
            span.keyframes.retime(&Retime::all(&|key: Time| {
                let own = moved(Time::from_ticks(key.ticks().saturating_sub(was)));
                Time::from_ticks(own.ticks().saturating_sub(start).max(0))
            }));
            span.before = Time::from_ticks(-start);
        }
        self.0.retain(|span| span.before > Time::ZERO);
    }

    /// Дополняет ключи клипа, который вырос влево на `grown`, теми, что стояли на этой части раньше.
    pub(super) fn give_back(&self, keyframes: &mut KnobKeyframes, grown: Time) {
        let away = |from: Time, by: Time| Time::from_ticks(from.ticks().saturating_sub(by.ticks()));
        // Часть клипа, которую ещё не вернули, кончается здесь.
        let mut end = grown;
        for span in self.0.iter().rev() {
            if end <= Time::ZERO {
                return;
            }
            // Начало клипа по часам этой части.
            let shift = away(span.before, grown);
            let start = away(Time::ZERO, shift).max(Time::ZERO);
            let on_span = |at: Time| Time::from_ticks(at.ticks() + shift.ticks());
            if start < end {
                let mut lost = span.keyframes.window(on_span(start), on_span(end));
                lost.shift_right(start);
                put_before(keyframes, &lost);
            }
            end = start;
        }
    }

    /// Клип снова начинается раньше на `grown`: ключи этой части стоят уже на нём самом.
    pub(super) fn grow(&mut self, grown: Time) {
        for span in &mut self.0 {
            span.before = Time::from_ticks(span.before.ticks().saturating_sub(grown.ticks()));
        }
        self.0.retain(|span| span.before > Time::ZERO);
    }
}

/// Ставит ключи `lost` перед нынешними. Ручка, с которой анимацию сняли, стоит и на возвращённой части.
fn put_before(keyframes: &mut KnobKeyframes, lost: &KnobKeyframes) {
    let known: Vec<_> = lost.iter().map(|(key, _)| key).collect();
    for key in known {
        let (Some(before), Some(now)) = (lost.track(key), keyframes.track(key)) else {
            continue;
        };
        let Some(first) = now.keys().first().map(|first| first.at) else {
            continue;
        };
        // Повтор и так заполняет клип любой длины.
        if now.repeat().is_some() {
            continue;
        }
        let earlier = before.keys().iter().filter(|key| key.at < first);
        let whole = earlier.chain(now.keys()).cloned().collect();
        if let Ok(whole) = KeyframeTrack::from_keys(whole) {
            keyframes.replace(key, whole);
        }
    }
}

impl crate::model::weight::Weight for PastKeys {
    fn heap(&self) -> usize {
        self.0.heap()
    }
}

weighs!(PastSpan {
    heap: [keyframes],
    lists: [],
    plain: [before],
    shared: [],
});
