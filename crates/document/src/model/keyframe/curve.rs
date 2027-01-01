//! Ход значения между двумя ключами: кривая Безье в долях отрезка.
//!
//! Обе оси отрезка идут от 0 до 1: по одной время, по другой путь от значения первого ключа к
//! значению второго. Готовые виды плавности — частные случаи кривой, поэтому клип можно
//! разрезать посреди разгона: каждая половина получит свой точный кусок.
use super::Spring;

/// Точка, которая тянет кривую к себе. Время и путь — в долях отрезка между ключами.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveHandle {
    time: f32,
    value: f32,
}

essence::essence! {
    struct CurveHandle { time, value }
}

impl CurveHandle {
    /// Время прижимается к отрезку: иначе кривая пошла бы назад. `None` — не число.
    pub fn new(time: f32, value: f32) -> Option<Self> {
        (time.is_finite() && value.is_finite()).then(|| Self {
            time: time.clamp(0.0, 1.0),
            value,
        })
    }

    pub const fn time(self) -> f32 {
        self.time
    }

    pub const fn value(self) -> f32 {
        self.value
    }

    /// На прямой обе доли равны.
    fn is_straight(self) -> bool {
        self.time == self.value
    }
}

/// Плавный ход: первая точка задаёт, как он начинается, вторая — как заканчивается.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    pub start: CurveHandle,
    pub finish: CurveHandle,
}

essence::essence! {
    struct Curve { start, finish }
}

/// Как значение идёт от ключа к следующему.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Easing {
    /// Стоит до следующего ключа, затем меняется скачком.
    Hold,
    Curve(Curve),
    /// Перелетает цель, качается и успокаивается.
    Spring(Spring),
}

essence::essence! {
    enum Easing { Hold, Curve(part), Spring(part) }
}

/// Готовые виды плавности.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EasingPreset {
    /// С одной скоростью.
    #[default]
    Linear,
    SmoothStart,
    SmoothFinish,
    SmoothBoth,
    Hold,
}

const fn handle(time: f32, value: f32) -> CurveHandle {
    CurveHandle { time, value }
}

const STRAIGHT_START: CurveHandle = handle(1.0 / 3.0, 1.0 / 3.0);
const STRAIGHT_FINISH: CurveHandle = handle(2.0 / 3.0, 2.0 / 3.0);
/// Мягкий разгон и мягкое торможение, как в большинстве редакторов.
const SMOOTH_START: CurveHandle = handle(0.42, 0.0);
const SMOOTH_FINISH: CurveHandle = handle(0.58, 1.0);

impl EasingPreset {
    pub const ALL: [Self; 5] = [
        Self::Linear,
        Self::SmoothStart,
        Self::SmoothFinish,
        Self::SmoothBoth,
        Self::Hold,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::SmoothStart => "Smooth start",
            Self::SmoothFinish => "Smooth finish",
            Self::SmoothBoth => "Smooth start and finish",
            Self::Hold => "Hold, then jump",
        }
    }

    pub const fn easing(self) -> Easing {
        let (start, finish) = match self {
            Self::Linear => (STRAIGHT_START, STRAIGHT_FINISH),
            Self::SmoothStart => (SMOOTH_START, STRAIGHT_FINISH),
            Self::SmoothFinish => (STRAIGHT_START, SMOOTH_FINISH),
            Self::SmoothBoth => (SMOOTH_START, SMOOTH_FINISH),
            Self::Hold => return Easing::Hold,
        };
        Easing::Curve(Curve { start, finish })
    }
}

impl Default for Easing {
    fn default() -> Self {
        EasingPreset::default().easing()
    }
}

impl Easing {
    /// Готовый вид с точно таким ходом. `None` — кривую настроили руками или разрезали.
    pub fn preset(self) -> Option<EasingPreset> {
        EasingPreset::ALL
            .into_iter()
            .find(|preset| preset.easing() == self)
    }

    /// Доля пути, пройденная к доле времени `time`.
    pub fn progress(self, time: f64) -> f64 {
        match self {
            Self::Hold if time < 1.0 => 0.0,
            Self::Hold => 1.0,
            Self::Curve(curve) => curve.progress(time),
            Self::Spring(spring) => spring.progress(time),
        }
    }

    /// Во сколько раз быстрее ровного хода значение идёт в доле времени `time`.
    pub fn pace(self, time: f64) -> f64 {
        match self {
            Self::Hold => 0.0,
            Self::Curve(curve) => curve.pace(time),
            Self::Spring(spring) => spring.pace(time),
        }
    }

    /// Делит ход в доле времени `time`: обе части повторяют его точно.
    pub(super) fn split(self, time: f64) -> (Self, Self) {
        match self {
            Self::Hold => (Self::Hold, Self::Hold),
            Self::Curve(curve) => {
                let (before, after) = curve.split(time);
                (Self::Curve(before), Self::Curve(after))
            }
            Self::Spring(spring) => {
                let (before, after) = spring.split(time);
                (Self::Spring(before), Self::Spring(after))
            }
        }
    }

    /// Тот же ход, пройденный назад. Скачок назад так не записать: его делит на ключи тот, кто
    /// переворачивает дорожку.
    pub(super) fn reversed(self) -> Self {
        match self {
            Self::Hold => Self::Hold,
            Self::Curve(curve) => {
                let turned = |handle: CurveHandle| CurveHandle {
                    time: 1.0 - handle.time,
                    value: 1.0 - handle.value,
                };
                Self::Curve(Curve {
                    start: turned(curve.finish),
                    finish: turned(curve.start),
                })
            }
            Self::Spring(spring) => Self::Spring(spring.reversed()),
        }
    }

    /// Сколько отрезков прямой нужно, чтобы нарисовать ход гладко.
    pub const fn detail(self) -> u32 {
        match self {
            Self::Hold | Self::Curve(_) => 40,
            Self::Spring(_) => 160,
        }
    }
}

/// Столько делений пополам дают точность выше, чем у `f32`.
const SEARCH_STEPS: u32 = 32;

impl Curve {
    /// Ровный ход.
    pub const STRAIGHT: Self = Self {
        start: STRAIGHT_START,
        finish: STRAIGHT_FINISH,
    };

    fn pace(self, time: f64) -> f64 {
        if self.is_straight() {
            return 1.0;
        }
        let at = self.position_at(time);
        let way = bezier_slope(self.start.value, self.finish.value, at);
        // У отвесной кривой скорость бесконечна: показать можно лишь очень большую.
        let spent = bezier_slope(self.start.time, self.finish.time, at).max(STEEPEST);
        way / spent
    }

    fn is_straight(self) -> bool {
        self.start.is_straight() && self.finish.is_straight()
    }

    fn progress(self, time: f64) -> f64 {
        if self.is_straight() {
            return time;
        }
        bezier(self.start.value, self.finish.value, self.position_at(time))
    }

    /// Место на кривой, где время равно `time`. По времени кривая только растёт.
    fn position_at(self, time: f64) -> f64 {
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..SEARCH_STEPS {
            let middle = (low + high) / 2.0;
            if bezier(self.start.time, self.finish.time, middle) < time {
                low = middle;
            } else {
                high = middle;
            }
        }
        (low + high) / 2.0
    }

    fn split(self, time: f64) -> (Self, Self) {
        if self.is_straight() || time <= 0.0 || time >= 1.0 {
            return (self, self);
        }
        let at = self.position_at(time);
        let axis = |first: f32, second: f32| split_axis(f64::from(first), f64::from(second), at);
        let times = axis(self.start.time, self.finish.time);
        let values = axis(self.start.value, self.finish.value);
        let part = |half: usize| {
            let point = |index: usize| CurveHandle {
                time: times[half][index].clamp(0.0, 1.0) as f32,
                value: values[half][index] as f32,
            };
            Self {
                start: point(0),
                finish: point(1),
            }
        };
        (part(0), part(1))
    }
}

/// Кубическая кривая от 0 до 1 с двумя управляющими точками.
fn bezier(first: f32, second: f32, at: f64) -> f64 {
    let rest = 1.0 - at;
    3.0 * rest * rest * at * f64::from(first)
        + 3.0 * rest * at * at * f64::from(second)
        + at * at * at
}

/// Почти отвесный ход: делить на ноль нельзя.
const STEEPEST: f64 = 0.01;

/// Наклон той же кривой.
fn bezier_slope(first: f32, second: f32, at: f64) -> f64 {
    let (first, second, rest) = (f64::from(first), f64::from(second), 1.0 - at);
    3.0 * rest * rest * first + 6.0 * rest * at * (second - first) + 3.0 * at * at * (1.0 - second)
}

/// Управляющие точки обеих половин по одной оси, каждая в долях своей половины.
fn split_axis(first: f64, second: f64, at: f64) -> [[f64; 2]; 2] {
    let between = |from: f64, to: f64| from + (to - from) * at;
    // Построение де Кастельжо: середины отрезков, затем середины середин.
    let (start, middle, end) = (
        between(0.0, first),
        between(first, second),
        between(second, 1.0),
    );
    let (before, after) = (between(start, middle), between(middle, end));
    let cut = between(before, after);
    // Часть без длины по этой оси никуда не ведёт: её форма ни на что не влияет.
    let share = |value: f64, from: f64, to: f64, fallback: f64| {
        if (to - from).abs() < 1e-9 {
            fallback
        } else {
            (value - from) / (to - from)
        }
    };
    [
        [
            share(start, 0.0, cut, 1.0 / 3.0),
            share(before, 0.0, cut, 2.0 / 3.0),
        ],
        [
            share(after, cut, 1.0, 1.0 / 3.0),
            share(end, cut, 1.0, 2.0 / 3.0),
        ],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_starts_slowly_ends_slowly_and_always_arrives() {
        let progress = |preset: EasingPreset, time| preset.easing().progress(time);
        assert_eq!(progress(EasingPreset::Linear, 0.3), 0.3);
        assert!(progress(EasingPreset::SmoothBoth, 0.1) < 0.05);
        assert!(progress(EasingPreset::SmoothBoth, 0.9) > 0.95);
        assert!((progress(EasingPreset::SmoothBoth, 0.5) - 0.5).abs() < 1e-6);
        assert!(progress(EasingPreset::SmoothStart, 0.2) < 0.15);
        assert!(progress(EasingPreset::SmoothFinish, 0.8) > 0.85);
        assert_eq!(progress(EasingPreset::Hold, 0.99), 0.0);
        for preset in EasingPreset::ALL {
            assert!(progress(preset, 0.0).abs() < 1e-6);
            assert!((progress(preset, 1.0) - 1.0).abs() < 1e-6);
            let steps: Vec<_> = (0..=50)
                .map(|step| progress(preset, f64::from(step) / 50.0))
                .collect();
            assert!(steps.windows(2).all(|pair| pair[0] <= pair[1]));
        }
    }

    #[test]
    fn both_parts_of_a_cut_curve_repeat_it_exactly() {
        let overshoot = Easing::Curve(Curve {
            start: handle(0.2, 0.9),
            finish: handle(0.4, 1.4),
        });
        for whole in [EasingPreset::SmoothBoth.easing(), overshoot] {
            for cut in [0.1, 0.37, 0.8] {
                let (left, right) = whole.split(cut);
                let middle = whole.progress(cut);
                for step in 0..=10 {
                    let share = f64::from(step) / 10.0;
                    let expected = whole.progress(cut * share);
                    assert!((left.progress(share) * middle - expected).abs() < 1e-4);
                    let expected = whole.progress(cut + (1.0 - cut) * share);
                    let shown = middle + right.progress(share) * (1.0 - middle);
                    assert!((shown - expected).abs() < 1e-4, "{cut} {share}");
                }
            }
        }
    }

    #[test]
    fn every_preset_is_recognised_and_a_cut_piece_is_not() {
        for preset in EasingPreset::ALL {
            assert_eq!(preset.easing().preset(), Some(preset));
        }
        let (left, _) = EasingPreset::SmoothBoth.easing().split(0.4);
        assert_eq!(left.preset(), None);
        assert_eq!(CurveHandle::new(f32::NAN, 0.0), None);
    }
}
