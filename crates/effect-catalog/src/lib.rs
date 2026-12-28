//! Каталог эффектов: что за эффект, какие у него ручки и чем он рисуется.
//!
//! Эффект описывает файл `effect.toml`, а рисуют шейдеры WGSL, лежащие рядом.
//! Из одного описания получаются и ручки в инспекторе, и запись в проект, и ключи анимации, поэтому всё ссылается на постоянный [`property::Id`] ручки: новое
//! название или другой порядок ничего не ломают.
pub mod built_in;
mod changes;
mod description;
mod effect;
mod files;
mod fingerprint;
mod machine;
mod pass;
mod settings;
mod sound;
mod tile;

pub use changes::Changes;
pub use description::{DescriptionError, FORMAT_VERSION, MOST_STEPS, Problem};
pub use effect::{Effect, EffectTarget, Role};
pub use files::EffectFiles;
pub use fingerprint::Fingerprint;
pub use machine::{Count, Machine, MachineStep, Memory, MemoryShape};
pub use pass::{Canvas, Pass, PassPicture, Shader, Stage};
pub use settings::{KnobValues, Settings};
pub use sound::SoundEffect;
pub use tile::{Comparison, Scene, Tile};
