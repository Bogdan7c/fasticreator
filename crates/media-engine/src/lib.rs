//! Медиадвижок Fasticut на библиотеках FFmpeg.
//!
//! Граница крейта: на вход приходит описание [`timeline::Timeline`], наружу выходят
//! готовые кадры, звук и результаты задач. Типы FFmpeg, egui и документ монтажа
//! границу не пересекают.
mod decode;
pub mod error;
mod ff;
pub mod gpu;
pub mod render;
#[cfg(test)]
mod test_support;
pub mod time;
pub mod timeline;

pub use decode::video::DecodePath;
