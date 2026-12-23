//! Варианты поверхности под одной точкой: ровный участок и вещи, которые вырезала сеть.
use super::{
    Facet,
    patch::Patch,
    plane::{LEAST_CELLS, plane_at},
    rectangle::rectangle,
    scene::Scene,
    space::dot,
};
use neural::follow::Cutout;
use projection::{Point, Quad};

/// Настолько вещь может отклоняться от своей плоскости: банка и рука плоскими не считаются.
const FLAT_ENOUGH: f64 = 28.0;
/// Участок без вырезанной вещи — запасной ответ: у него нет собственных краёв.
const BARE_PLANE: f64 = 0.9;
/// Меньше похожий на прямоугольник ответ хуже, чем никакого.
const LEAST_FIT: f64 = 0.35;
/// Два ответа с такой общей частью — один и тот же.
const SAME: f64 = 0.85;

/// Без повторов, от маленькой к большой и ещё не прижатые к краям. Точка — в долях сторон
/// картинки.
pub(super) fn guesses(scene: &Scene, at: Point, cutouts: &[Cutout]) -> Vec<Facet> {
    let Some(cell) = scene.cell_at(at) else {
        return Vec::new();
    };
    let Some((plane, flat)) = plane_at(scene, cell) else {
        return Vec::new();
    };
    let is_flat = |cell: usize| {
        let spot = scene.spot(cell);
        spot.is_some_and(|spot| dot(spot.normal, plane.normal) > FLAT_ENOUGH.to_radians().cos())
    };
    let things = cutouts.iter().filter(|cutout| cutout.silhouette.is_sound());
    let mut found: Vec<Facet> = things
        .filter_map(|cutout| {
            let whole = Patch {
                width: scene.width,
                cells: (0..scene.width * scene.height)
                    .map(|cell| cutout.silhouette.contains(scene.middle(cell)))
                    .collect(),
            };
            let thing = whole.opened().around(cell)?;
            let count = thing.count();
            if count < LEAST_CELLS {
                return None;
            }
            let (corners, likeness) = rectangle(scene, &thing, &plane)?;
            let flat = thing.indices().filter(|cell| is_flat(*cell)).count();
            Some(Facet {
                corners,
                fit: likeness * flat as f64 / count as f64,
            })
        })
        .collect();
    found.extend(flat.and_then(|flat| {
        let (corners, likeness) = rectangle(scene, &flat, &plane)?;
        Some(Facet {
            corners,
            fit: likeness * BARE_PLANE,
        })
    }));
    found.retain(|facet| facet.fit >= LEAST_FIT);
    listed(found)
}

fn listed(mut facets: Vec<Facet>) -> Vec<Facet> {
    facets.sort_by(|a, b| b.fit.total_cmp(&a.fit));
    let mut kept: Vec<Facet> = Vec::new();
    for facet in facets {
        if !kept
            .iter()
            .any(|known| is_same(&known.corners, &facet.corners))
        {
            kept.push(facet);
        }
    }
    kept.sort_by(|a, b| a.corners.area().total_cmp(&b.corners.area()));
    kept
}

/// Номер самой правдоподобной: похожа на прямоугольник, видна целиком и не мелочь вроде буквы на
/// вывеске. `clarity` — насколько заметны края каждой.
pub(super) fn likeliest(facets: &[Facet], clarity: &[f64]) -> usize {
    /// Столько доверия остаётся, если краёв не видно совсем.
    const NO_EDGES: f64 = 0.4;
    /// Поверхности с такой стороной, в долях ширины кадра, и крупнее одинаково годны.
    const LARGE_ENOUGH: f64 = 0.12;
    let score = |(facet, clarity): (&Facet, &f64)| {
        let side = facet.corners.area().sqrt();
        let size = (side / LARGE_ENOUGH).min(1.0).sqrt();
        facet.fit * (NO_EDGES + (1.0 - NO_EDGES) * clarity) * size
    };
    let scores = facets.iter().zip(clarity).map(score).enumerate();
    let best = scores.max_by(|(_, a), (_, b)| a.total_cmp(b));
    best.map_or(0, |(index, _)| index)
}

/// Совпадают ли четырёхугольники почти целиком. Сравниваем размер и место углов: для похожих
/// фигур это то же, что доля общей площади.
fn is_same(a: &Quad, b: &Quad) -> bool {
    let areas = [a.area(), b.area()];
    let size = areas[0].max(areas[1]).sqrt();
    let apart =
        a.0.iter()
            .zip(&b.0)
            .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]));
    let mean = apart.sum::<f64>() / 4.0;
    areas[0].min(areas[1]) / areas[0].max(areas[1]) > SAME && mean < size * (1.0 - SAME)
}
