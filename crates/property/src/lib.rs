//! Ручки: что можно покрутить, в каких пределах и какое значение видно в нужный момент.
//!
//! Описание ручки — текст: из него получаются строка инспектора, запись в проект, ключи анимации
//! и подсказка. Поэтому всё ссылается на постоянный [`Id`]: новое название или другой порядок
//! ничего не ломают.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `description` | Чтение ручек из TOML и ошибки с местом |
//! | `knob`, `curve_knob`, `toning` | Виды ручек, единицы и пределы |
//! | `value`, `shape`, `form` | Значение и ход между двумя значениями |
//! | `links` | Кто от чьего значения зависит; круги отклоняются |
//! | `samples` | Значения с зависимостями на нужный момент, каждое считается один раз |
mod curve_knob;
pub mod description;
mod form;
mod id;
mod knob;
mod links;
mod samples;
mod shape;
mod toning;
mod value;

pub use curve_knob::{CurveAxis, CurveKnob};
pub use form::{Form, FormKnob, FormPoint, Passage};
pub use id::Id;
pub use knob::{
    Choice, ChoiceOption, ColorKnob, ColorSpace, Course, GradientKnob, GridKnob, Interpolation,
    Knob, KnobKind, NumberKnob, Opacity, Precision, Span, Unit, VectorKnob, VectorRole, Visibility,
    holds,
};
pub use links::{Circle, Links};
pub use samples::{Need, Samples, Values};
pub use shape::{Curve, CurveEnds, Gradient, GradientStop, Grid};
pub use toning::{KnobScope, RangeKnob, TonesKnob, WarperKnob, WheelKnob};
pub use value::KnobValue;
