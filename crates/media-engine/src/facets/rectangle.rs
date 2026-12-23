//! Прямоугольник, который лежит на плоскости и плотнее всего накрывает участок кадра.
//!
//! Углы ищутся в пространстве, а не на картинке: поэтому закруглённый экран, коробка с оторванным
//! уголком и рама, которую частично закрыли, всё равно получают четыре прямых угла.
use super::{
    centered,
    patch::Patch,
    scene::Scene,
    shared,
    space::{Plane, dot, plus},
};
use projection::{Point, Quad};

/// Такую долю точек с каждого края считаем мусором.
const STRAY: f64 = 0.01;
/// Столько точек участка хватает: углы потом всё равно ставят видимые края.
const SAMPLES: usize = 1500;

/// Прямоугольник на картинке, в единицах [`super::Facet`], и насколько он похож на участок.
/// `None` — плоскость видна ребром или уходит за горизонт.
pub(super) fn rectangle(scene: &Scene, patch: &Patch, plane: &Plane) -> Option<(Quad, f64)> {
    let sides = plane.sides();
    let step = (patch.count() / SAMPLES).max(1);
    let depth = dot(plane.at, plane.normal);
    let mut places = Vec::with_capacity(SAMPLES * 2);
    for cell in patch.indices().step_by(step) {
        // Место берём не из рельефа, а там, где луч камеры встречает плоскость: так ровнее.
        let ray = scene.ray(centered(scene.middle(cell), scene.aspect));
        let along = depth / dot(ray, plane.normal);
        if !along.is_finite() || along <= 0.0 {
            return None;
        }
        let from = plus([0.0; 3], ray, along);
        let from = plus(from, plane.at, -1.0);
        places.push(sides.map(|side| dot(from, side)));
    }
    let tightest = (0..90)
        .map(|turn| Frame::around(&places, f64::from(turn).to_radians()))
        .min_by(|a, b| a.area().total_cmp(&b.area()))?;
    let mut corners = [[0.0; 2]; 4];
    for (corner, [x, y]) in corners.iter_mut().zip(tightest.corners()) {
        let place = plus(plus(plane.at, sides[0], x), sides[1], y);
        *corner = scene.seen_at(place)?;
    }
    let quad = upright(Quad(corners));
    if !quad.is_visible_plane() {
        return None;
    }
    let likeness = likeness(scene, patch, &quad);
    Some((quad, likeness))
}

/// Повёрнутая рамка вокруг точек плоскости.
struct Frame {
    turn: [f64; 2],
    low: Point,
    high: Point,
}

impl Frame {
    fn around(places: &[Point], turn: f64) -> Self {
        let (sin, cos) = turn.sin_cos();
        let edges = |numbers: &mut dyn Iterator<Item = f64>| -> [f64; 2] {
            let mut numbers: Vec<f64> = numbers.collect();
            let last = numbers.len() - 1;
            let stray = (last as f64 * STRAY).round() as usize;
            let low = *numbers.select_nth_unstable_by(stray, f64::total_cmp).1;
            let high = *numbers
                .select_nth_unstable_by(last - stray, f64::total_cmp)
                .1;
            // Участок ровный, поэтому отброшенный край возвращаем.
            let more = (high - low) * STRAY / (1.0 - 2.0 * STRAY);
            [low - more, high + more]
        };
        let across = edges(&mut places.iter().map(|[x, y]| cos * x + sin * y));
        let down = edges(&mut places.iter().map(|[x, y]| cos * y - sin * x));
        Self {
            turn: [sin, cos],
            low: [across[0], down[0]],
            high: [across[1], down[1]],
        }
    }

    fn area(&self) -> f64 {
        (self.high[0] - self.low[0]) * (self.high[1] - self.low[1])
    }

    fn corners(&self) -> [Point; 4] {
        let [sin, cos] = self.turn;
        let ([left, top], [right, bottom]) = (self.low, self.high);
        [[left, top], [right, top], [right, bottom], [left, bottom]]
            .map(|[x, y]| [cos * x - sin * y, sin * x + cos * y])
    }
}

/// Те же углы, начиная с левого верхнего на картинке и дальше по часовой стрелке: так надпись на
/// поверхности встанет не вверх ногами и не зеркально.
pub(super) fn upright(Quad(mut corners): Quad) -> Quad {
    let turn =
        |[a, b, c]: [Point; 3]| (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
    if turn([corners[0], corners[1], corners[2]]) < 0.0 {
        corners.reverse();
    }
    // Первые два угла — верхние, второй и третий — правые.
    let fits = |shift: usize| {
        let [a, b, c, d]: [Point; 4] = std::array::from_fn(|index| corners[(index + shift) % 4]);
        b[0] + c[0] - a[0] - d[0] + c[1] + d[1] - a[1] - b[1]
    };
    let best = (0..4).max_by(|a, b| fits(*a).total_cmp(&fits(*b)));
    corners.rotate_left(best.unwrap_or_default());
    Quad(corners)
}

/// Доля общего у участка и четырёхугольника. Часть за краем кадра не в счёт: её никто не видел.
fn likeness(scene: &Scene, patch: &Patch, quad: &Quad) -> f64 {
    let quad = quad.map(|corner| {
        let [x, y] = shared(corner, scene.aspect);
        [x * scene.width as f64, y * scene.height as f64]
    });
    let (mut common, mut any) = (0_usize, 0_usize);
    for (cell, is_inside) in patch.cells.iter().enumerate() {
        let at = [
            (cell % scene.width) as f64 + 0.5,
            (cell / scene.width) as f64 + 0.5,
        ];
        let is_covered = contains(&quad, at);
        common += usize::from(*is_inside && is_covered);
        any += usize::from(*is_inside || is_covered);
    }
    common as f64 / any.max(1) as f64
}

/// Внутри ли выпуклого четырёхугольника точка, если его углы идут по часовой стрелке.
fn contains(quad: &Quad, [x, y]: Point) -> bool {
    (0..4).all(|index| {
        let ([ax, ay], [bx, by]) = (quad.0[index], quad.0[(index + 1) % 4]);
        (bx - ax) * (y - ay) - (by - ay) * (x - ax) >= 0.0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_start_at_the_top_left_and_go_clockwise() {
        let known = Quad([[0.1, 0.0], [0.9, 0.2], [0.8, 0.7], [0.0, 0.5]]);
        for shift in 0..4 {
            let mut turned = known.0;
            turned.rotate_left(shift);
            assert_eq!(upright(Quad(turned)), known);
            turned.reverse();
            assert_eq!(upright(Quad(turned)), known);
        }
    }
}
