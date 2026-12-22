//! Какие кнопки под просмотром помещаются в узкую панель.
//!
//! Play и «вписать» видны всегда. Остальное уходит по важности, а не с правого края:
//! иначе в маленьком окне первой пропадала бы кнопка Play.

use crate::theme::shape::ICON_BUTTON;

/// Расстояние между кнопками полосы.
pub(super) const GAP: f32 = 6.0;
pub(super) const SIDE_INSET: f32 = 10.0;
pub(super) const PLAY_SIZE: f32 = 32.0;

/// Отступы, Play с промежутками и «вписать».
const ALWAYS: f32 = 2.0 * SIDE_INSET + PLAY_SIZE + 2.0 * GAP + ICON_BUTTON;
const TIMECODE: f32 = super::timecode::FIELD_SIZE.x + GAP;
/// Значок и подпись соотношения сторон.
const ASPECT: f32 = ICON_BUTTON + GAP + 36.0 + GAP;
/// Пара кнопок: шаги по кадрам или переходы к краям.
const BUTTON_PAIR: f32 = 2.0 * (ICON_BUTTON + GAP);
/// Кнопка записи голоса правее остальных: Play из-за неё не сходит с середины.
pub(super) const RECORD: f32 = ICON_BUTTON + GAP;
/// Длительность: одиннадцать знаков одной ширины.
const DURATION: f32 = 84.0 + GAP;
const MONITOR: f32 = ICON_BUTTON + GAP;
const METER: f32 = 56.0 + GAP;
/// Подпись ускоренного хода.
const SHUTTLE: f32 = 36.0 + GAP;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct TransportParts {
    pub timecode: bool,
    pub aspect: bool,
    pub steps: bool,
    pub record: bool,
    pub jumps: bool,
    pub duration: bool,
    pub monitor: bool,
    pub meter: bool,
}

/// `width` — ширина всей полосы, `shuttle` — видна ли подпись ускоренного хода.
pub(super) fn parts_for(width: f32, shuttle: bool) -> TransportParts {
    let mut left = width - ALWAYS - if shuttle { SHUTTLE } else { 0.0 };
    // Более важное, которое не влезло, не уступает место менее важному.
    let mut fits = |part: f32| {
        left -= part;
        left >= 0.0
    };
    TransportParts {
        timecode: fits(TIMECODE),
        aspect: fits(ASPECT),
        steps: fits(BUTTON_PAIR),
        record: fits(RECORD),
        jumps: fits(BUTTON_PAIR),
        duration: fits(DURATION),
        monitor: fits(MONITOR),
        meter: fits(METER),
    }
}

/// Ширина центральной группы вокруг Play.
pub(super) fn playback_width(parts: TransportParts) -> f32 {
    let pairs = f32::from(u8::from(parts.steps) + u8::from(parts.jumps));
    PLAY_SIZE + pairs * BUTTON_PAIR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn less_important_parts_leave_first() {
        assert_eq!(parts_for(ALWAYS, false), TransportParts::default());
        let steps_only = parts_for(ALWAYS + TIMECODE + ASPECT + BUTTON_PAIR, false);
        assert!(steps_only.steps && !steps_only.jumps && !steps_only.duration);
        let everything = parts_for(1000.0, true);
        assert!(everything.meter && everything.monitor && everything.duration);
        // Подпись хода занимает место, поэтому наименее важное уступает ей.
        let tight = ALWAYS + TIMECODE + ASPECT + BUTTON_PAIR;
        assert!(!parts_for(tight, true).steps);
    }
}
