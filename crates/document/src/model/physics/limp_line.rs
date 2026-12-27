//! Какой линию видно, когда её ведёт физика: верёвка — по узелкам, пружина — витками между концами.
use crate::model::mask::MaskVector;
use std::sync::Arc;

/// Ход линии в точках клипа: по списку точек на каждую прядь и на каждый обрывок.
pub type LimpCourse = Arc<[Vec<MaskVector>]>;

/// Точек на виток: столько, чтобы гладкая кривая через них не отличалась от настоящей.
const POINTS_A_COIL: u32 = 8;
/// Прямые хвостики пружины, доля её длины с каждой стороны.
const TAILS: f32 = 0.08;
/// Насколько виток заходит на соседний, доля его ширины: пружину видно чуть сбоку.
const OVERLAP: f32 = 0.22;

/// Витки от `from` до `to`. Без витков — прямая.
pub fn coiled([from, to]: [MaskVector; 2], coils: u32, width: f32) -> LimpCourse {
    let way = to.minus(from);
    let length = way.length();
    if coils == 0 || length <= 0.0 {
        return [vec![from, to]].into();
    }
    let along = way.times(1.0 / length);
    let across = along.turned(90.0);
    let count = coils * POINTS_A_COIL;
    let body = (0..=count).map(|number| {
        let part = number as f32 / count as f32;
        let turn = part * coils as f32 * std::f32::consts::TAU;
        let base = from.plus(way.times(TAILS + (1.0 - 2.0 * TAILS) * part));
        // Сжатая пружина не должна вылезать за свои концы.
        let overlap = (width * OVERLAP).min(length * TAILS) * (1.0 - turn.cos());
        base.plus(across.times(turn.sin() * width / 2.0))
            .plus(along.times(overlap))
    });
    let ends = [from, to];
    let points = ends[..1].iter().copied().chain(body).chain([to]);
    [points.collect()].into()
}
