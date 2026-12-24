//! Ручки: что можно покрутить, в каких пределах и какое значение видно в нужный момент.
//!
//! Описание ручки — текст: из него получаются строка инспектора, запись в проект, ключи анимации
//! и подсказка. Поэтому всё ссылается на постоянный [`Id`]: новое название или другой порядок
//! ничего не ломают.
mod curve_knob;
pub mod description;
mod id;
mod knob;
mod shape;
mod toning;
mod value;

pub use curve_knob::{CurveAxis, CurveKnob};
pub use id::Id;
pub use knob::{
    Choice, ChoiceOption, ColorKnob, ColorSpace, Course, GradientKnob, GridKnob, Interpolation,
    Knob, KnobKind, NumberKnob, Opacity, Precision, Span, Unit, VectorKnob, VectorRole, Visibility,
};
pub use shape::{Curve, CurveEnds, Gradient, GradientStop, Grid};
pub use toning::{KnobScope, RangeKnob, TonesKnob, WarperKnob, WheelKnob};
pub use value::KnobValue;
