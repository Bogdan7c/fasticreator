//! Предмет без крошек: в таком виде его показывают под мышью. Сама маска строится по нетронутому ответу сети.
use neural::follow::Silhouette;

/// Пятно меньше такой доли кадра под мышью только рябит. Это не настройка: на готовую маску число не влияет.
const SMALLEST: f64 = 0.001;

/// Убирает мелкие пятна вокруг предмета и закрывает мелкие дырки в нём. Самое большое пятно остаётся всегда.
pub fn tidied(silhouette: &Silhouette) -> Silhouette {
    let side = silhouette.side();
    let smallest = (f64::from(side) * f64::from(side) * SMALLEST).ceil() as usize;
    let place = |column: u32, row: u32| (row * side + column) as usize;
    let mut cells: Vec<bool> = (0..side * side)
        .map(|place| silhouette.has_cell(place % side, place / side))
        .collect();
    // Сначала предмет: дырка, полная крошек, должна закрыться целиком.
    for is_own in [true, false] {
        let spots = spots(&cells, side as usize, is_own);
        let largest = spots.iter().map(Vec::len).max().unwrap_or(0);
        let small = spots
            .iter()
            .filter(|spot| spot.len() < smallest && spot.len() < largest);
        for cell in small.flatten() {
            cells[*cell] = !is_own;
        }
    }
    Silhouette::from_cells(side, |column, row| cells[place(column, row)])
}

/// Клетки одного вида, собранные в пятна: соседями считаются клетки с общей стороной.
fn spots(cells: &[bool], side: usize, is_own: bool) -> Vec<Vec<usize>> {
    let mut is_seen = vec![false; cells.len()];
    let mut found = Vec::new();
    for start in 0..cells.len() {
        if is_seen[start] || cells[start] != is_own {
            continue;
        }
        is_seen[start] = true;
        let mut spot = vec![start];
        let mut next = 0;
        while let Some(cell) = spot.get(next).copied() {
            next += 1;
            let (column, row) = (cell % side, cell / side);
            let near = [
                (column > 0).then(|| cell - 1),
                (column + 1 < side).then(|| cell + 1),
                (row > 0).then(|| cell - side),
                (row + 1 < side).then(|| cell + side),
            ];
            for other in near.into_iter().flatten() {
                if !is_seen[other] && cells[other] == is_own {
                    is_seen[other] = true;
                    spot.push(other);
                }
            }
        }
        found.push(spot);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: u32 = 64;

    fn is_square(from: u32, size: u32, column: u32, row: u32) -> bool {
        let is_in = |place| (from..from + size).contains(&place);
        is_in(column) && is_in(row)
    }

    #[test]
    fn crumbs_go_away_and_pinholes_close() {
        let whole = Silhouette::from_cells(SIDE, |x, y| is_square(10, 30, x, y));
        let crumbs = Silhouette::from_cells(SIDE, |x, y| {
            let is_hole = is_square(20, 2, x, y);
            let is_crumb = y == 60 && x % 2 == 0;
            is_square(10, 30, x, y) && !is_hole || is_crumb
        });
        assert_eq!(tidied(&crumbs), whole);
        // Заметная дыра и отдельная часть предмета остаются.
        let ring = Silhouette::from_cells(SIDE, |x, y| {
            is_square(10, 30, x, y) && !is_square(20, 8, x, y) || is_square(50, 8, x, y)
        });
        assert_eq!(tidied(&ring), ring);
    }

    #[test]
    fn a_tiny_object_is_not_a_crumb() {
        let dot = Silhouette::from_cells(SIDE, |x, y| (x, y) == (5, 7));
        assert_eq!(tidied(&dot), dot);
        let nothing = Silhouette::from_cells(SIDE, |_, _| false);
        assert_eq!(tidied(&nothing), nothing);
    }
}
