//! Сетка изгибов. Между узлами изгиб меняется гладко: соседние места держат друг друга, и на прямых
//! линиях не видно изломов. Шейдер `render/shaders/steady.wgsl` повторяет эту арифметику.
pub(crate) const COLUMNS: usize = 12;
pub(crate) const ROWS: usize = 8;
/// Дальше этого, в ширинах картинки, узел не сдвигается: сильный изгиб виден как резина.
pub(crate) const MOST_BEND: f64 = 0.012;
/// Сколько раз уточняем обратный перевод. Изгиб мал, и хватает двух.
const REFINEMENTS: usize = 2;

/// Сдвиг каждого узла в ширинах картинки, строка за строкой.
pub(crate) type Bends = [[f32; 2]; COLUMNS * ROWS];

/// Где стоит узел. Единица — ширина картинки, ноль — её середина.
pub(super) fn node(number: usize, aspect: f64) -> [f64; 2] {
    let (column, row) = (number % COLUMNS, number / COLUMNS);
    [
        column as f64 / (COLUMNS - 1) as f64 - 0.5,
        (row as f64 / (ROWS - 1) as f64 - 0.5) * aspect,
    ]
}

/// Веса четырёх соседних узлов гладкой кривой; `share` — место между вторым и третьим.
fn weights(share: f64) -> [f64; 4] {
    let rest = 1.0 - share;
    let (square, cube) = (share * share, share * share * share);
    [
        rest * rest * rest / 6.0,
        (3.0 * cube - 6.0 * square + 4.0) / 6.0,
        (-3.0 * cube + 3.0 * square + 3.0 * share + 1.0) / 6.0,
        cube / 6.0,
    ]
}

/// Изгиб в точке картинки.
pub(super) fn bend_at(bends: &Bends, aspect: f64, [x, y]: [f64; 2]) -> [f64; 2] {
    let along = |share: f64, count: usize| {
        let place = share.clamp(0.0, 1.0) * (count - 1) as f64;
        (place.floor(), place.fract())
    };
    let (column, across) = along(x + 0.5, COLUMNS);
    let (row, down) = along(y / aspect + 0.5, ROWS);
    let (across, down) = (weights(across), weights(down));
    let near = |start: f64, step: usize, count: usize| {
        (start as isize + step as isize - 1).clamp(0, count as isize - 1) as usize
    };
    let mut sum = [0.0; 2];
    for (line, tall) in down.iter().enumerate() {
        for (place, wide) in across.iter().enumerate() {
            let number = near(row, line, ROWS) * COLUMNS + near(column, place, COLUMNS);
            for (sum, bend) in sum.iter_mut().zip(bends[number]) {
                *sum += tall * wide * f64::from(bend);
            }
        }
    }
    sum
}

/// Точка до изгиба, если после него она стоит в `bent`.
pub(super) fn unbent(bends: &Bends, aspect: f64, bent: [f64; 2]) -> [f64; 2] {
    let mut point = bent;
    for _ in 0..REFINEMENTS {
        let bend = bend_at(bends, aspect, point);
        point = [bent[0] - bend[0], bent[1] - bend[1]];
    }
    point
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bend_is_smooth_and_can_be_undone() {
        let aspect = 9.0 / 16.0;
        let same: Bends = [[0.01, -0.004]; COLUMNS * ROWS];
        let bend = bend_at(&same, aspect, [0.31, -0.2]);
        assert!((bend[0] - 0.01).abs() < 1e-8 && (bend[1] + 0.004).abs() < 1e-8);

        // Один узел тянут сильнее всего, что бывает: соседние места уходят за ним понемногу.
        let mut pulled: Bends = [[0.0; 2]; COLUMNS * ROWS];
        let number = 4 * COLUMNS + 6;
        pulled[number] = [MOST_BEND as f32, 0.0];
        let [x, y] = node(number, aspect);
        let strength = |away: f64| bend_at(&pulled, aspect, [x + away, y])[0];
        assert!(strength(0.0) > strength(0.05) && strength(0.05) > strength(0.1));
        assert!(strength(0.3).abs() < 1e-12);
        for point in [[x, y], [x + 0.03, y - 0.02], [-0.5, 0.28]] {
            let bend = bend_at(&pulled, aspect, point);
            let bent = [point[0] + bend[0], point[1] + bend[1]];
            let back = unbent(&pulled, aspect, bent);
            let miss = (back[0] - point[0]).hypot(back[1] - point[1]);
            assert!(miss < 1e-4, "{point:?} {miss}");
        }
    }
}
