//! Единственное место, где решается, чему равна ручка в нужный момент.
//!
//! Порядок один для клипа, эффекта, маски и титра: своё значение или ключи, затем пределы.
//! Инспектор, ручки на кадре, просмотр и экспорт получают ответ отсюда же, поэтому совпадают.
use super::{KeyValue, KeyframeTrack};
use crate::model::time::Time;
use property::Knob;

/// Значение ручки `knob` в момент `at` от начала клипа.
///
/// `own` действует, пока ключей нет. Плавная кривая вправе проскочить цель, но не предел ручки.
pub fn settled<V: KeyValue>(knob: &Knob, own: &V, keys: Option<&KeyframeTrack<V>>, at: Time) -> V {
    let moved = keys.and_then(|track| track.evaluate(at));
    let shown = moved.and_then(|value| value.within(knob));
    // Значение чужого вида могло остаться от другой версии эффекта: тогда действует своё.
    shown
        .or_else(|| own.within(knob))
        .unwrap_or_else(|| own.clone())
}
