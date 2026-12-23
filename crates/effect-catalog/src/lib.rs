//! Каталог эффектов: что за эффект, какие у него ручки и какие значения они принимают.
//!
//! Эффект описывает файл `effect.toml`, а рисуют шейдеры WGSL, лежащие рядом.
//! Из одного описания получаются и ручки в инспекторе, и запись в проект, и ключи анимации, поэтому всё ссылается на постоянный [`Id`] ручки: новое
//! название или другой порядок ничего не ломают.
pub mod built_in;
mod changes;
mod curve_knob;
mod description;
mod files;
mod fingerprint;
mod id;
mod knob;
mod pass;
mod settings;
mod shape;
mod tile;
mod toning;
mod value;

pub use changes::Changes;
pub use curve_knob::{CurveAxis, CurveKnob};
pub use description::{DescriptionError, FORMAT_VERSION, Problem};
pub use files::EffectFiles;
pub use fingerprint::Fingerprint;
pub use id::Id;
pub use knob::{
    Choice, ChoiceOption, ColorKnob, ColorSpace, Course, Effect, EffectTarget, GradientKnob,
    GridKnob, Interpolation, Knob, KnobKind, NumberKnob, Opacity, Precision, Role, Span, Unit,
    VectorKnob, VectorRole, Visibility,
};
pub use pass::{Canvas, Pass, PassPicture, Shader};
pub use settings::{KnobValues, Settings};
pub use shape::{Curve, CurveEnds, Gradient, GradientStop, Grid};
pub use tile::{Comparison, Scene, Tile};
pub use toning::{KnobScope, RangeKnob, TonesKnob, WarperKnob, WheelKnob};
pub use value::KnobValue;
