//! Ручки цветокоррекции: круг, границы зон яркости, диапазон оттенков и сетка цвета.
use crate::{Grid, Span};

/// Круг: куда увести цвет и насколько сделать светлее.
///
/// Значение — три числа `[к синему, к красному, ступени яркости]`. Первые два лежат в круге
/// радиусом 1 и направлены так же, как на векторскопе: куда потянули круг, туда уйдёт и след.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelKnob {
    pub(crate) brightness: Span,
}

impl WheelKnob {
    /// Круг, который ничего не меняет. Он же заводской.
    pub const AT_REST: [f32; 3] = [0.0; 3];

    /// Пределы яркости в ступенях.
    pub const fn brightness(&self) -> Span {
        self.brightness
    }

    /// Ближайшее значение: цвет не выходит за круг и при этом не меняет направления.
    pub(crate) fn accepted(&self, [blue, red, stops]: [f32; 3]) -> [f32; 3] {
        let reach = blue.hypot(red).max(1.0);
        [blue / reach, red / reach, self.brightness.clamp(stops)]
    }
}

/// Границы зон: где кончаются тени и где начинаются света, в ступенях от среднего серого.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TonesKnob {
    pub(crate) default: [f32; 2],
    pub(crate) limits: Span,
}

impl TonesKnob {
    /// Заводские границы.
    pub const fn at_rest(&self) -> [f32; 2] {
        self.default
    }

    /// Отрезок яркости, по которому ходят границы.
    pub const fn limits(&self) -> Span {
        self.limits
    }

    /// Тени не могут кончаться выше, чем начинаются света.
    pub(crate) fn accepted(&self, borders: [f32; 2]) -> [f32; 2] {
        let [shadows, highlights] = borders.map(|border| self.limits.clamp(border));
        [shadows, highlights.max(shadows)]
    }
}

/// Диапазон оттенков: что сделать с одним цветом, не трогая остальных.
///
/// Значение — четыре числа `[середина, оттенок, насыщенность, яркость]`. Середина стоит на круге
/// оттенков, где 0 и 1 — красный; остальные три — от -1 до 1. Ширины у диапазона нет: он плавно
/// переходит в соседний, поэтому ни один цвет не остаётся между ними.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeKnob {
    pub(crate) home: f32,
    pub(crate) places: Span,
}

impl RangeKnob {
    /// Заводское значение: середина на своём месте, цвет не меняется.
    pub const fn at_rest(&self) -> [f32; 4] {
        [self.home, 0.0, 0.0, 0.0]
    }

    /// Где может стоять середина.
    pub const fn places(&self) -> Span {
        self.places
    }

    pub(crate) fn accepted(&self, [place, changes @ ..]: [f32; 4]) -> [f32; 4] {
        let [hue, saturation, brightness] = changes.map(|change: f32| change.clamp(-1.0, 1.0));
        [self.places.clamp(place), hue, saturation, brightness]
    }
}

/// Сетка на круге цвета: столбцы — оттенки, строки — кольца насыщенности от середины к краю.
///
/// Сдвиг узла — `[к синему, к красному]` в радиусах круга, как у [`WheelKnob`]. Первый оттенок
/// смотрит к синему, дальше узлы идут к красному. Середина узлом не считается: серое остаётся серым.
#[derive(Debug, Clone, PartialEq)]
pub struct WarperKnob {
    pub(crate) at_rest: Grid,
}

impl WarperKnob {
    /// Меньше трёх оттенков круга не образуют.
    pub(crate) const FEWEST_HUES: usize = 3;
    /// Цветность на краю круга, в тех же единицах, что на векторскопе: здесь кончаются цвета
    /// обычной съёмки, а всё насыщеннее сдвигается вместе с краем.
    pub const REACH: f32 = 0.33;
    /// Дальше противоположного края цвет увести нельзя.
    pub const SHIFTS: Span = Span {
        least: -2.0,
        most: 2.0,
    };

    /// Место узла, пока его не сдвинули: `[к синему, к красному]` в радиусах круга.
    pub fn home([hues, rings]: [usize; 2], index: usize) -> [f32; 2] {
        let turn = (index % hues) as f32 / hues as f32 * std::f32::consts::TAU;
        let reach = (index / hues + 1) as f32 / rings as f32;
        [turn.cos() * reach, turn.sin() * reach]
    }

    /// Сколько оттенков и колец.
    pub fn size(&self) -> [usize; 2] {
        self.at_rest.size()
    }
}

/// Прибор, на котором видно работу ручки. Он показывается, пока её крутят.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnobScope {
    Waveform,
    Parade,
    Vectorscope,
}
