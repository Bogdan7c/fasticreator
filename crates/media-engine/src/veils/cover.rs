//! Из карты отличий — пятно того, что закрывает поверхность.
//!
//! Один порог не годится: высокий рвёт руку на куски, низкий собирает шум. Поэтому пятно растёт от
//! точек, которые отличаются сильно, по точкам, которые отличаются хоть немного.
use super::{POINTS, SIDE};

/// Пороги в единицах карты: сильное отличие, слабое и край самого пятна.
const STRONG: u32 = 80;
const WEAK: u32 = 42;
const EDGE: [f32; 2] = [36.0, 80.0];
/// Меньшее пятно — сор, меньшая дыра в пятне — место, где рука случайно похожа на поверхность.
const LEAST_SPOT: usize = POINTS / 1200;
const LARGEST_HOLE: usize = POINTS / 200;
/// На столько точек края сближаются, чтобы срастить куски одной руки.
const BRIDGE: usize = 6;

/// Насколько закрыта каждая точка: ноль — видна, 255 — закрыта.
pub(super) fn cover(strangeness: &[u8]) -> Vec<u8> {
    let near = blurred(strangeness, 2);
    let wide = blurred(strangeness, 4);
    let weak: Vec<bool> = near.iter().map(|it| *it >= WEAK).collect();
    let mut spot = vec![false; POINTS];
    for area in areas(&weak) {
        let is_strong = area.iter().any(|point| wide[*point] >= STRONG);
        if is_strong && area.len() >= LEAST_SPOT {
            area.iter().for_each(|point| spot[*point] = true);
        }
    }
    if !spot.contains(&true) {
        return vec![0; POINTS];
    }
    let mut spot = grown(&grown(&spot, BRIDGE, true), BRIDGE, false);
    let outside: Vec<bool> = spot.iter().map(|it| !it).collect();
    for hole in areas(&outside) {
        if hole.len() <= LARGEST_HOLE {
            hole.iter().for_each(|point| spot[*point] = true);
        }
    }
    // Внутри пятна закрыто всё, а у его края решает сама точка: так контур остаётся точным.
    let inside = grown(&spot, 3, false);
    let around = grown(&spot, 2, true);
    let soft = blurred(strangeness, 1);
    (0..POINTS)
        .map(|point| {
            if inside[point] {
                return 255;
            }
            if !around[point] {
                return 0;
            }
            let share = (soft[point] as f32 - EDGE[0]) / (EDGE[1] - EDGE[0]);
            (share.clamp(0.0, 1.0) * 255.0) as u8
        })
        .collect()
}

/// Среднее по квадрату со стороной `2 * reach + 1`.
fn blurred(map: &[u8], reach: usize) -> Vec<u32> {
    let numbers: Vec<u32> = map.iter().map(|it| u32::from(*it)).collect();
    let once = across(&numbers, reach);
    let area = (2 * reach as u32 + 1).pow(2);
    across(&once, reach)
        .into_iter()
        .map(|sum| sum / area)
        .collect()
}

/// Сумма по отрезку строки; ответ повёрнут набок, поэтому второй такой проход идёт по столбцам.
fn across(numbers: &[u32], reach: usize) -> Vec<u32> {
    let mut turned = vec![0; POINTS];
    for (row, line) in numbers.as_chunks::<SIDE>().0.iter().enumerate() {
        let at = |place: isize| line[place.clamp(0, SIDE as isize - 1) as usize];
        let reach = reach as isize;
        let mut sum: u32 = (-reach..=reach).map(at).sum();
        for column in 0..SIDE {
            turned[column * SIDE + row] = sum;
            let place = column as isize;
            sum = sum + at(place + reach + 1) - at(place - reach);
        }
    }
    turned
}

/// Пятно, выросшее (`value`) или ужатое на `reach` точек во все стороны.
fn grown(spot: &[bool], reach: usize, value: bool) -> Vec<bool> {
    let touched: Vec<u8> = spot.iter().map(|it| u8::from(*it == value)).collect();
    let once = across(
        &touched.iter().map(|it| u32::from(*it)).collect::<Vec<_>>(),
        reach,
    );
    across(&once, reach)
        .into_iter()
        .map(|count| if count > 0 { value } else { !value })
        .collect()
}

/// Связные куски.
fn areas(map: &[bool]) -> Vec<Vec<usize>> {
    let mut left = map.to_vec();
    let mut found = Vec::new();
    for start in 0..POINTS {
        if !left[start] {
            continue;
        }
        left[start] = false;
        let mut area = vec![start];
        let mut next = 0;
        while let Some(&point) = area.get(next) {
            next += 1;
            let column = point % SIDE;
            let sides = [
                (column > 0).then(|| point - 1),
                (column + 1 < SIDE).then_some(point + 1),
                point.checked_sub(SIDE),
                Some(point + SIDE).filter(|below| *below < POINTS),
            ];
            for side in sides.into_iter().flatten() {
                if left[side] {
                    left[side] = false;
                    area.push(side);
                }
            }
        }
        found.push(area);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Карта, где правило говорит, насколько точка отличается.
    fn map(rule: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let points = (0..POINTS).map(|point| rule(point % SIDE, point / SIDE));
        points.collect()
    }

    fn at(cover: &[u8], column: usize, row: usize) -> u8 {
        cover[row * SIDE + column]
    }

    #[test]
    fn an_arm_is_whole_even_where_it_looks_like_the_surface() {
        let arm = map(|x, y| {
            let is_arm = (100..180).contains(&y) && x < 300;
            // Просвет поперёк руки и слабое место внутри неё.
            let is_gap = (150..158).contains(&x);
            let is_faint = (220..250).contains(&x);
            match (is_arm, is_gap, is_faint) {
                (true, true, _) => 6,
                (true, _, true) => 60,
                (true, ..) => 200,
                _ => 10,
            }
        });
        let cover = cover(&arm);
        for column in [20, 154, 235, 290] {
            assert_eq!(at(&cover, column, 140), 255, "{column}");
        }
        assert_eq!((at(&cover, 340, 140), at(&cover, 100, 60)), (0, 0));
        // Край стоит там же, где у самой руки, с точностью до пары точек.
        assert!(at(&cover, 60, 103) > 200 && at(&cover, 60, 95) == 0);
    }

    #[test]
    fn grain_and_a_faint_change_are_not_covers() {
        let grain = map(|x, y| {
            if (x * 7919 + y * 104_729) % 97 == 0 {
                255
            } else {
                12
            }
        });
        assert!(cover(&grain).iter().all(|it| *it == 0));
        assert!(cover(&map(|_, _| 60)).iter().all(|it| *it == 0));
        assert!(cover(&map(|_, _| 255)).iter().all(|it| *it == 255));
    }
}
