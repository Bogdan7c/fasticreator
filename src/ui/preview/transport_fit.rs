//! Какие кнопки под просмотром помещаются в узкую панель.
//!
//! Воспроизведение, поле времени и «вписать» видны всегда. Остальное уходит по важности, а не с правого
//! края: иначе в маленьком окне первой пропадала бы кнопка Play.

/// Расстояние между кнопками полосы.
pub(super) const GAP: f32 = 6.0;
/// Отступ, поле времени и Play вместе с промежутками, а у правого края — «вписать».
const ALWAYS: f32 = 10.0 + 92.0 + GAP + 24.0 + GAP + 36.0;
/// Значок и подпись соотношения сторон.
const ASPECT: f32 = 22.0 + GAP + 34.0 + GAP;
/// Пара кнопок: шаги по кадрам или переходы к краям.
const BUTTON_PAIR: f32 = 2.0 * (22.0 + GAP);
/// Длительность с запасом на широкие цифры.
const DURATION: f32 = 84.0 + GAP;
const MONITOR: f32 = 22.0 + GAP;
const METER: f32 = 52.0 + GAP;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct TransportParts {
    pub aspect: bool,
    pub steps: bool,
    pub jumps: bool,
    pub duration: bool,
    pub monitor: bool,
    pub meter: bool,
}

/// `width` — ширина всей полосы.
pub(super) fn parts_for(width: f32) -> TransportParts {
    let mut left = width - ALWAYS;
    // Более важное, которое не влезло, не уступает место менее важному.
    let mut fits = |part: f32| {
        left -= part;
        left >= 0.0
    };
    TransportParts {
        aspect: fits(ASPECT),
        steps: fits(BUTTON_PAIR),
        jumps: fits(BUTTON_PAIR),
        duration: fits(DURATION),
        monitor: fits(MONITOR),
        meter: fits(METER),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn less_important_parts_leave_first() {
        assert_eq!(parts_for(ALWAYS), TransportParts::default());
        let steps_only = parts_for(ALWAYS + ASPECT + BUTTON_PAIR);
        assert!(steps_only.steps && !steps_only.jumps && !steps_only.duration);
        let everything = parts_for(1000.0);
        assert!(everything.meter && everything.monitor && everything.duration);
    }
}
