//! Гладкая линия вокруг предмета, который известен клетками.
use neural::follow::Silhouette;
use std::collections::HashMap;

/// Замкнутые линии; точки — в долях сторон кадра. Последняя точка соединяется с первой.
pub type Loops = Vec<Vec<[f32; 2]>>;

/// Линии вокруг предмета и вокруг дыр в нём.
pub fn outline_of(silhouette: &Silhouette) -> Loops {
    let side = silhouette.side() as i32;
    let cell = |column: i32, row: i32| {
        let is_own = u32::try_from(column)
            .ok()
            .zip(u32::try_from(row).ok())
            .is_some_and(|(column, row)| silhouette.has_cell(column, row));
        f32::from(u8::from(is_own))
    };
    // Клетки крупнее точек экрана. Среднее по соседям превращает лесенку в плавный склон.
    let smooth = |column: i32, row: i32| {
        let mut sum = 0.0;
        for (y, by_row) in [(-1, 1.0), (0, 2.0), (1, 1.0)] {
            for (x, by_column) in [(-1, 1.0), (0, 2.0), (1, 1.0)] {
                sum += cell(column + x, row + y) * by_row * by_column;
            }
        }
        sum / 16.0
    };
    // Поле шире кадра на две клетки: линия предмета, который ушёл за край, тоже замкнута.
    let width = (side + 4) as usize;
    let field: Vec<f32> = (0..width * width)
        .map(|place| smooth((place % width) as i32 - 2, (place / width) as i32 - 2))
        .collect();
    let share = |at: f32| ((at - 2.0 + 0.5) / side as f32).clamp(0.0, 1.0);
    loops(&field, width)
        .into_iter()
        .map(|points| points.into_iter().map(|at| at.map(share)).collect())
        .collect()
}

/// Картинка, в которой каждая точка говорит, какая её доля занята предметом.
pub struct Coverage {
    pub width: usize,
    /// По строкам сверху вниз.
    pub shares: Vec<f32>,
}

/// Настолько точек картинки линия вправе отойти от найденного края. Какие точки уберут, решает последний знак покрытия, поэтому у двух обводок одного и того же края линии расходятся до
/// двух таких отступов.
pub const OUTLINE_TOLERANCE: f32 = 0.35;

/// Линии вокруг того, что занято больше чем наполовину, в точках картинки: ноль — её левый верхний угол. Соринки
/// мельче нескольких точек пропущены, а лишние точки на прямых убраны.
pub fn outline_of_coverage(coverage: &Coverage) -> Loops {
    /// Площадь самой мелкой линии, в точках картинки.
    const SPECK: f32 = 6.0;
    if coverage.width == 0 {
        return Loops::new();
    }
    // Поле шире на точку с каждой стороны: предмет, который лежит у края, тоже обведён целиком.
    let width = coverage.width + 2;
    let mut field = vec![0.0; width];
    for row in coverage.shares.chunks(coverage.width) {
        field.push(0.0);
        field.extend_from_slice(row);
        field.resize(field.len().next_multiple_of(width), 0.0);
    }
    field.extend(std::iter::repeat_n(0.0, width));
    let found = loops(&field, width).into_iter();
    let found = found.filter(|ring| enclosed(ring).abs() >= SPECK);
    found
        .map(|ring| straightened(&ring, OUTLINE_TOLERANCE))
        .filter(|ring| ring.len() >= 3)
        // Значения стоят посередине точек, а поле сдвинуто на одну.
        .map(|ring| {
            ring.into_iter()
                .map(|at| at.map(|side| side - 0.5))
                .collect()
        })
        .collect()
}

/// Площадь внутри линии; знак говорит, в какую сторону её обошли.
fn enclosed(ring: &[[f32; 2]]) -> f32 {
    let pairs = ring.iter().zip(ring.iter().cycle().skip(1));
    pairs.map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f32>() / 2.0
}

/// Та же замкнутая линия без точек, которые от неё почти не отходят.
fn straightened(ring: &[[f32; 2]], tolerance: f32) -> Vec<[f32; 2]> {
    // Линию делят надвое в самой дальней от начала точке: концы обеих половин остаются на месте.
    let away = |at: &[f32; 2]| (at[0] - ring[0][0]).hypot(at[1] - ring[0][1]);
    let far = (0..ring.len()).max_by(|a, b| away(&ring[*a]).total_cmp(&away(&ring[*b])));
    let far = far.unwrap_or(0);
    let mut closed = ring.to_vec();
    closed.push(ring[0]);
    let mut kept = vec![false; closed.len()];
    (kept[0], kept[far]) = (true, true);
    let mut spans = vec![(0, far), (far, closed.len() - 1)];
    while let Some((from, to)) = spans.pop() {
        let [a, b] = [closed[from], closed[to]];
        let way = [b[0] - a[0], b[1] - a[1]];
        let long = way[0].hypot(way[1]);
        let off = |at: [f32; 2]| {
            let own = [at[0] - a[0], at[1] - a[1]];
            if long > 0.0 {
                (own[0] * way[1] - own[1] * way[0]).abs() / long
            } else {
                own[0].hypot(own[1])
            }
        };
        let most = (from + 1..to).max_by(|x, y| off(closed[*x]).total_cmp(&off(closed[*y])));
        if let Some(most) = most.filter(|most| off(closed[*most]) > tolerance) {
            kept[most] = true;
            spans.extend([(from, most), (most, to)]);
        }
    }
    let points = ring.iter().zip(kept);
    points
        .filter(|(_, kept)| *kept)
        .map(|(at, _)| *at)
        .collect()
}

/// Сторона квадратика между четырьмя соседними значениями: номер значения и направление от него.
type Side = (usize, bool);

/// Обходит поле квадратиками и сшивает отрезки в линии. Предмет — там, где больше половины.
fn loops(field: &[f32], width: usize) -> Vec<Vec<[f32; 2]>> {
    const HALF: f32 = 0.5;
    let is_in = |place: usize| field[place] > HALF;
    let mut next: HashMap<Side, Vec<Side>> = HashMap::new();
    for place in (0..field.len().saturating_sub(width)).filter(|place| place % width + 1 < width) {
        let corners = [place, place + 1, place + width + 1, place + width];
        let [a, b, c, d] = corners.map(is_in);
        // Стороны квадратика: верх, право, низ, лево. `true` — сторона идёт вправо, `false` — вниз.
        let sides = [
            (place, true),
            (place + 1, false),
            (place + width, true),
            (place, false),
        ];
        let mut join =
            |from: usize, to: usize| next.entry(sides[from]).or_default().push(sides[to]);
        // Предмет всегда справа от линии, поэтому отрезки соседних квадратиков продолжают друг друга.
        match (a, b, c, d) {
            (true, false, false, false) => join(0, 3),
            (false, true, false, false) => join(1, 0),
            (false, false, true, false) => join(2, 1),
            (false, false, false, true) => join(3, 2),
            (true, true, false, false) => join(1, 3),
            (false, true, true, false) => join(2, 0),
            (false, false, true, true) => join(3, 1),
            (true, false, false, true) => join(0, 2),
            (true, true, true, false) => join(2, 3),
            (true, true, false, true) => join(1, 2),
            (true, false, true, true) => join(0, 1),
            (false, true, true, true) => join(3, 0),
            (true, false, true, false) => {
                join(0, 3);
                join(2, 1);
            }
            (false, true, false, true) => {
                join(1, 0);
                join(3, 2);
            }
            (true, true, true, true) | (false, false, false, false) => {}
        }
    }
    let crossing = |(place, is_right): Side| {
        let other = if is_right { place + 1 } else { place + width };
        let along = (HALF - field[place]) / (field[other] - field[place]);
        let (x, y) = ((place % width) as f32, (place / width) as f32);
        if is_right {
            [x + along, y]
        } else {
            [x, y + along]
        }
    };
    let mut starts: Vec<Side> = next.keys().copied().collect();
    // Порядок линий не должен зависеть от случайного порядка таблицы.
    starts.sort_unstable();
    let mut found = Vec::new();
    for start in starts {
        let mut points = Vec::new();
        let mut at = start;
        while let Some(to) = next.get_mut(&at).and_then(Vec::pop) {
            points.push(crossing(at));
            at = to;
        }
        if points.len() >= 3 {
            found.push(points);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn silhouette(side: u32, rule: impl Fn(u32, u32) -> bool) -> Silhouette {
        Silhouette::from_cells(side, rule)
    }

    /// Площадь со знаком: у дыры он другой.
    fn area(points: &[[f32; 2]]) -> f32 {
        let pairs = points.iter().zip(points.iter().cycle().skip(1));
        pairs.map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f32>() / 2.0
    }

    #[test]
    fn a_ring_has_an_outer_line_and_a_hole() {
        let ring = silhouette(64, |x, y| {
            let far = (f64::from(x) - 31.5).hypot(f64::from(y) - 31.5);
            (10.0..20.0).contains(&far)
        });
        let mut loops = outline_of(&ring);
        loops.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
        assert_eq!(loops.len(), 2);
        let radius =
            |points: &[[f32; 2]]| (area(points).abs() / std::f32::consts::PI).sqrt() * 64.0;
        assert!(
            (radius(&loops[0]) - 20.0).abs() < 0.7,
            "{}",
            radius(&loops[0])
        );
        assert!(
            (radius(&loops[1]) - 10.0).abs() < 0.7,
            "{}",
            radius(&loops[1])
        );
        assert!(
            area(&loops[0]) * area(&loops[1]) < 0.0,
            "дыру обходят в другую сторону"
        );
        // Лесенки нет: каждая точка почти на круге.
        for [x, y] in &loops[0] {
            let far = (x * 64.0 - 32.0).hypot(y * 64.0 - 32.0);
            assert!((far - 20.0).abs() < 0.8, "{far}");
        }
    }

    #[test]
    fn an_object_at_the_edge_and_an_empty_frame() {
        let whole = outline_of(&silhouette(16, |_, _| true));
        assert_eq!(whole.len(), 1);
        assert!(area(&whole[0]).abs() > 0.97, "{}", area(&whole[0]));
        assert!(outline_of(&silhouette(16, |_, _| false)).is_empty());
        // Две части, касающиеся углами, не теряют ни одного отрезка.
        let two = outline_of(&silhouette(16, |x, y| (x < 8) == (y < 8)));
        let sum: f32 = two.iter().map(|points| area(points).abs()).sum();
        assert!((sum - 0.5).abs() < 0.05, "{sum}");
    }
}
