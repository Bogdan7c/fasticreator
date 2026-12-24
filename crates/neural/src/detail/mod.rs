//! Больше точек и деталей в картинке: 720p в 4K, резкость старого или пережатого видео.
//!
//! | Часть | Чем занята |
//! |---|---|
//! | `layers` | Слои этих сетей |
//! | `model` | Собрать сеть по файлу весов |
//! | `tiles` | Разрезать кадр на плитки |
//! | `detailer` | Кадр → больше и чётче |
mod detailer;
mod layers;
mod model;
mod tiles;

pub use detailer::{Detailed, Detailer, Levels};
pub use model::DetailModel;

/// Файл весов в папке модели.
const FILES: [&str; 1] = ["weights.safetensors"];

#[cfg(test)]
mod tests;
