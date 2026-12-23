//! Рельеф кадра в пространстве. Сеть отдаёт расстояния с точностью до общей прибавки, а угол
//! объектива не называет вовсе; оба числа однозначно следуют из того, где точки видны в кадре.
use super::{
    centered,
    space::{Vector, unit},
};
use neural::relief::Relief;
use projection::Point;

/// Точек по каждой стороне, по которым ищем угол объектива: больше точности уже не добавляют.
const SAMPLES: u32 = 48;
/// Сколько раз уточняем прибавку к расстоянию.
const PASSES: usize = 30;

/// Точка рельефа. `None` в [`Scene`] — неба и бликов в пространстве нет.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spot {
    pub(super) place: Vector,
    pub(super) normal: Vector,
}

pub(super) struct Scene {
    pub(super) width: usize,
    pub(super) height: usize,
    /// Высота картинки, делённая на ширину.
    pub(super) aspect: f64,
    /// Расстояние до картинки, если её ширина — единица.
    focal: f64,
    spots: Vec<Option<Spot>>,
}

/// Точка рельефа и место, где её видно.
struct Seen {
    at: Point,
    place: Vector,
}

impl Scene {
    /// `None` — в кадре нет поверхностей или рельеф не похож на снимок.
    pub(super) fn new(relief: &Relief, aspect: f64) -> Option<Self> {
        let (width, height) = (relief.width(), relief.height());
        let spot = |column: u32, row: u32| relief.spots()[(row * width + column) as usize];
        let mut seen = Vec::new();
        for row in (0..height).step_by(height.div_ceil(SAMPLES) as usize) {
            for column in (0..width).step_by(width.div_ceil(SAMPLES) as usize) {
                let spot = spot(column, row);
                if spot.is_solid {
                    seen.push(Seen {
                        at: centered(relief.share(column, row), aspect),
                        place: spot.place.map(f64::from),
                    });
                }
            }
        }
        let (focal, farther) = camera(&seen)?;
        let spots = relief.spots().iter().map(|spot| {
            let [x, y, z] = spot.place.map(f64::from);
            let normal = unit(spot.normal.map(f64::from)).filter(|_| spot.is_solid)?;
            (z + farther > 0.0).then_some(Spot {
                place: [x, y, z + farther],
                normal,
            })
        });
        Some(Self {
            width: width as usize,
            height: height as usize,
            aspect,
            focal,
            spots: spots.collect(),
        })
    }

    pub(super) fn spot(&self, cell: usize) -> Option<&Spot> {
        self.spots[cell].as_ref()
    }

    /// Клетка рельефа под точкой в долях сторон картинки.
    pub(super) fn cell_at(&self, [x, y]: Point) -> Option<usize> {
        let is_inside = [x, y].iter().all(|share| (0.0..1.0).contains(share));
        let column = (x * self.width as f64) as usize;
        let row = (y * self.height as f64) as usize;
        is_inside.then(|| row.min(self.height - 1) * self.width + column.min(self.width - 1))
    }

    /// Середина клетки в долях сторон картинки.
    pub(super) fn middle(&self, cell: usize) -> Point {
        let (column, row) = (cell % self.width, cell / self.width);
        // Точка сети стоит на четверть клетки левее и выше, но вырез и края живут в клетках.
        [
            (column as f64 + 0.5) / self.width as f64,
            (row as f64 + 0.5) / self.height as f64,
        ]
    }

    /// Луч из камеры через точку картинки: расстояние вглубь у него — единица.
    pub(super) fn ray(&self, at: Point) -> Vector {
        [at[0] / self.focal, at[1] / self.focal, 1.0]
    }

    /// Где точка пространства видна на картинке. `None` — она за спиной камеры.
    pub(super) fn seen_at(&self, [x, y, z]: Vector) -> Option<Point> {
        (z > 1e-9).then(|| [x / z * self.focal, y / z * self.focal])
    }
}

/// Расстояние до картинки и прибавка к глубине, при которых точки видны там, где стоят.
fn camera(seen: &[Seen]) -> Option<(f64, f64)> {
    /// Меньше точек угол объектива не задают.
    const LEAST: usize = 16;
    /// Ближе к камере прибавка не подпускает: доля разброса глубины.
    const NEAREST: f64 = 1e-3;
    if seen.len() < LEAST {
        return None;
    }
    let depths = seen.iter().map(|seen| seen.place[2]);
    let (near, far) = depths.fold((f64::MAX, f64::MIN), |(near, far), depth| {
        (near.min(depth), far.max(depth))
    });
    let least = NEAREST * (far - near).max(1e-6) - near;
    let focal = |farther: f64| {
        let (mut fits, mut whole) = (0.0, 0.0);
        for Seen { at, place } in seen {
            let flat = [0, 1].map(|axis| place[axis] / (place[2] + farther));
            fits += flat[0] * at[0] + flat[1] * at[1];
            whole += flat[0] * flat[0] + flat[1] * flat[1];
        }
        fits / whole
    };
    let misses = |farther: f64| -> Vec<f64> {
        let focal = focal(farther);
        let miss = |seen: &Seen, axis: usize| {
            focal * seen.place[axis] / (seen.place[2] + farther) - seen.at[axis]
        };
        let both = seen.iter().flat_map(|seen| [miss(seen, 0), miss(seen, 1)]);
        both.collect()
    };
    let sum = |misses: &[f64]| misses.iter().map(|miss| miss * miss).sum::<f64>();
    let mut farther = least.max(0.0);
    let mut known = misses(farther);
    for _ in 0..PASSES {
        let nudge = 1e-4 * (farther - least + near + far).abs().max(1e-3);
        let slopes: Vec<f64> = misses(farther + nudge)
            .iter()
            .zip(&known)
            .map(|(after, before)| (after - before) / nudge)
            .collect();
        let pull: f64 = slopes.iter().zip(&known).map(|(a, b)| a * b).sum();
        let mut step = -pull / sum(&slopes).max(f64::MIN_POSITIVE);
        // Шаг, после которого стало хуже, укорачиваем.
        let better = (0..12).find_map(|_| {
            let wanted = (farther + step).max(least);
            let after = misses(wanted);
            step /= 2.0;
            (sum(&after) < sum(&known)).then_some((wanted, after))
        });
        let Some((next, after)) = better else {
            break;
        };
        (farther, known) = (next, after);
    }
    let focal = focal(farther);
    (focal.is_finite() && focal > 0.0).then_some((focal, farther))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lens_is_found_from_where_the_points_are_seen() {
        let (focal, farther) = (0.8, 1.7);
        let seen: Vec<Seen> = (0..100)
            .map(|index| {
                let at = [
                    f64::from(index % 10) / 10.0 - 0.45,
                    f64::from(index / 10) / 18.0 - 0.25,
                ];
                let depth = 2.0 + at[0] * 1.3 + (f64::from(index) * 0.7).sin() * 0.3;
                Seen {
                    at,
                    place: [
                        at[0] * depth / focal,
                        at[1] * depth / focal,
                        depth - farther,
                    ],
                }
            })
            .collect();
        let (found, shift) = camera(&seen).unwrap();
        assert!((found - focal).abs() < 1e-3, "{found}");
        assert!((shift - farther).abs() < 5e-3, "{shift}");
        assert!(camera(&seen[..10]).is_none());
    }
}
