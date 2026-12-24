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

/// Сторона квадратика между четырьмя соседними значениями: номер значения и направление от него.
type Side = (usize, bool);

/// Обходит поле квадратиками и сшивает отрезки в линии. Предмет — там, где больше половины.
fn loops(field: &[f32], width: usize) -> Vec<Vec<[f32; 2]>> {
    const HALF: f32 = 0.5;
    let is_in = |place: usize| field[place] > HALF;
    let mut next: HashMap<Side, Vec<Side>> = HashMap::new();
    for place in (0..width * (width - 1)).filter(|place| place % width + 1 < width) {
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
        let numbers: Vec<f32> = (0..side * side / 16)
            .map(|word| {
                let bits = (0..16).map(|bit| {
                    let place = word * 16 + bit;
                    u32::from(rule(place % side, place / side)) << bit
                });
                bits.sum::<u32>() as f32
            })
            .collect();
        Silhouette::read(side, &numbers).unwrap()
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
