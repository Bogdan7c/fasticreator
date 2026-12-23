//! Ручки цветокоррекции: круг и границы зон яркости.
use crate::Span;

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

/// Прибор, на котором видно работу ручки. Он показывается, пока её крутят.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnobScope {
    Waveform,
    Parade,
    Vectorscope,
}
