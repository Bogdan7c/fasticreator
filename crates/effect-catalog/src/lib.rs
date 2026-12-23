//! Каталог эффектов: что за эффект, какие у него ручки и какие значения они принимают.
//!
//! Эффект описывает файл `effect.toml`. Из одного описания получаются и ручки в инспекторе, и
//! запись в проект, и ключи анимации, поэтому всё ссылается на постоянный [`Id`] ручки: новое
//! название или другой порядок ничего не ломают.
pub mod built_in;
mod description;
mod id;
mod knob;
mod settings;
mod value;

pub use description::{DescriptionError, FORMAT_VERSION, Problem};
pub use id::Id;
pub use knob::{
    Choice, ChoiceOption, ColorKnob, ColorSpace, Effect, EffectTarget, Interpolation, Knob,
    KnobKind, NumberKnob, Opacity, Precision, Span, Unit, VectorKnob, VectorRole, Visibility,
};
pub use settings::{KnobValues, Settings};
pub use value::KnobValue;
