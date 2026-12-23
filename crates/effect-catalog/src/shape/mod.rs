//! Значения ручек сложнее числа: кривая, градиент и сетка.
//!
//! Собрать негодное значение нельзя: числа конечны, точки стоят по порядку, их разумное число.
mod curve;
mod gradient;
mod grid;

pub use curve::{Curve, CurveEnds};
pub use gradient::{Gradient, GradientStop};
pub use grid::Grid;

fn mix(from: f32, to: f32, progress: f32) -> f32 {
    from + (to - from) * progress
}

fn mix_all<const N: usize>(from: [f32; N], to: [f32; N], progress: f32) -> [f32; N] {
    std::array::from_fn(|part| mix(from[part], to[part], progress))
}
