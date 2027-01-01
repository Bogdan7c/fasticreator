//! Медиадвижок Fasticreator на библиотеках FFmpeg.
//!
//! Граница крейта: на вход приходит описание [`timeline::Timeline`], наружу выходят
//! готовые кадры, звук и результаты задач. Типы FFmpeg, egui и документ монтажа
//! границу не пересекают.
pub mod analysis;
pub mod audio;
pub mod cleaning;
pub mod color_range;
pub mod copies;
mod course;
pub mod cutouts;
mod decode;
pub mod denoise;
pub mod detail;
pub mod effect_cost;
pub mod error;
pub mod export;
pub mod faces;
pub mod facets;
/// Неисправности, которые вносят проверки.
#[cfg(any(test, feature = "test-support"))]
pub mod faults;
mod ff;
pub mod films;
mod fingerprint;
pub mod journal;
pub mod looking;
#[cfg(test)]
mod one_coder_tests;
pub mod playback;
pub mod proxies;
pub mod recording;
pub mod render;
pub mod reshape;
pub mod scopes;
pub mod smooth;
pub mod snaps;
pub mod stacks;
pub mod steady;
mod surface;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod time;
pub mod timeline;
pub mod tracking;
pub mod transcript;
pub mod used_mark;
pub mod veils;
pub mod versions;

pub use decode::stream::DecodePath;
/// Видеокарта, на которой работает движок: её открывает тот, кто его запускает.
pub use fingerprint::SeenFile;
pub use gpu::{Gpu, Validation};
/// Очередь нейросетей: одна на все задания редактора.
pub use neural::Neural;
