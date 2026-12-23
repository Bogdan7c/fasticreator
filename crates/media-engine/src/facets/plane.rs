//! Ровный участок вокруг точки: туда же повёрнут и на той же плоскости лежит.
use super::{
    patch::Patch,
    scene::{Scene, Spot},
    space::{Plane, Vector, dot, plus, unit},
};

/// Настолько соседние точки одной плоскости могут отличаться наклоном: сеть слегка волнит даже
/// ровную стену.
const SAME_TILT: f64 = 16.0;
/// Настолько точка может отстоять от плоскости, в долях расстояния до неё.
const SAME_PLANE: f64 = 0.02;
/// Каждый раз плоскость уточняется по участку, который на неё лёг.
const PASSES: usize = 4;
/// Меньший участок — случайность, а не поверхность.
pub(super) const LEAST_CELLS: usize = 60;
/// Столько точек хватает, чтобы провести плоскость.
const SAMPLES: usize = 4000;

/// Плоскость под клеткой и участок, который на ней лежит. `None` — там нет поверхности. Участок
/// `None`, если вокруг ничего ровного нет, но наклон в самой точке известен.
pub(super) fn plane_at(scene: &Scene, cell: usize) -> Option<(Plane, Option<Patch>)> {
    let mut plane = under(scene, cell)?;
    let mut flat = None;
    let same_tilt = SAME_TILT.to_radians().cos();
    for _ in 0..PASSES {
        let allowed = dot(plane.at, plane.at).sqrt() * SAME_PLANE;
        let is_on = |spot: &Spot| {
            dot(spot.normal, plane.normal) > same_tilt && plane.away(spot.place) < allowed
        };
        let near = Patch {
            width: scene.width,
            cells: (0..scene.width * scene.height)
                .map(|cell| scene.spot(cell).is_some_and(is_on))
                .collect(),
        };
        let Some(patch) = near.opened().around(cell) else {
            break;
        };
        if let Some(better) = fitted(scene, &patch, plane) {
            plane = better;
        }
        flat = Some(patch);
    }
    let flat = flat.filter(|flat| flat.count() >= LEAST_CELLS);
    Some((plane, flat))
}

/// Наклон и место в самой точке: середина по соседям, потому что один промах сети не должен
/// решать всё.
fn under(scene: &Scene, cell: usize) -> Option<Plane> {
    const REACH: usize = 2;
    let (column, row) = (cell % scene.width, cell / scene.width);
    let rows = row.saturating_sub(REACH)..(row + REACH + 1).min(scene.height);
    let mut spots = Vec::new();
    for row in rows {
        let columns = column.saturating_sub(REACH)..(column + REACH + 1).min(scene.width);
        spots.extend(columns.filter_map(|column| scene.spot(row * scene.width + column)));
    }
    scene.spot(cell)?;
    Some(Plane {
        at: median(&spots, |spot| spot.place),
        normal: unit(median(&spots, |spot| spot.normal))?,
    })
}

fn median(spots: &[&Spot], part: impl Fn(&Spot) -> Vector) -> Vector {
    [0, 1, 2].map(|axis| {
        let mut numbers: Vec<f64> = spots.iter().map(|spot| part(spot)[axis]).collect();
        let middle = numbers.len() / 2;
        *numbers.select_nth_unstable_by(middle, f64::total_cmp).1
    })
}

/// Плоскость, проведённая через точки участка. `None` — точки лежат на одной линии.
fn fitted(scene: &Scene, patch: &Patch, plane: Plane) -> Option<Plane> {
    let step = (patch.count() / SAMPLES).max(1);
    let spots: Vec<&Spot> = patch
        .indices()
        .step_by(step)
        .filter_map(|cell| scene.spot(cell))
        .collect();
    let at = median(&spots, |spot| spot.place);
    let [across, down] = plane.sides();
    // Отклонение от прежней плоскости раскладывается на наклоны вдоль двух её сторон.
    let mut sums = [0.0; 8];
    for spot in &spots {
        let from = plus(spot.place, at, -1.0);
        let (x, y) = (dot(from, across), dot(from, down));
        let off = dot(from, plane.normal);
        let parts = [1.0, x, y, off, x * x, x * y, y * y, 0.0];
        for (sum, part) in sums.iter_mut().zip(parts) {
            *sum += part;
        }
        sums[7] += x * off;
    }
    let y_off: f64 = spots
        .iter()
        .map(|spot| plus(spot.place, at, -1.0))
        .map(|from| dot(from, down) * dot(from, plane.normal))
        .sum();
    let [count, x, y, off, xx, xy, yy, x_off] = sums;
    let (xx, xy, yy) = (xx - x * x / count, xy - x * y / count, yy - y * y / count);
    let (x_off, y_off) = (x_off - x * off / count, y_off - y * off / count);
    let whole = xx * yy - xy * xy;
    if whole <= 1e-12 * xx * yy {
        return None;
    }
    let along = (x_off * yy - y_off * xy) / whole;
    let below = (y_off * xx - x_off * xy) / whole;
    let normal = plus(plus(plane.normal, across, -along), down, -below);
    Some(Plane {
        at,
        normal: unit(normal)?,
    })
}
