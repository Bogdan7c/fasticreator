//! Куда поставить куски, чтобы они накрыли весь неизвестный край. Каждый стоит десятую долю секунды,
//! поэтому там, где всё и так ясно, их нет.
use gpu::Size;

/// Ближе к краю куска сеть знает меньше: столько точек по краю должен перекрыть соседний кусок.
pub(super) const MARGIN: u32 = 32;

/// Клетки подсказки, как их прислала видеокарта: по шестнадцать в числе.
pub(super) struct Cells<'a> {
    pub(super) side: u32,
    pub(super) words: &'a [u32],
}

impl Cells<'_> {
    fn is_open(&self, column: u32, row: u32) -> bool {
        let place = row * self.side + column;
        self.words[(place / 16) as usize] >> (place % 16 * 2) & 3 == 1
    }
}

/// Левые верхние углы кусков со стороной `piece` на кадре `frame`.
pub(super) fn pieces(cells: &Cells<'_>, frame: Size, piece: u32) -> Vec<[u32; 2]> {
    let side = cells.side;
    let mut open: Vec<bool> = (0..side * side)
        .map(|place| cells.is_open(place % side, place / side))
        .collect();
    let extent = [frame.width, frame.height];
    // Клетка занимает на кадре точки от `first` до `last`, не включая последнюю.
    let first = |axis: usize, cell: u32| cell * extent[axis] / side;
    let last = |axis: usize, cell: u32| ((cell + 1) * extent[axis]).div_ceil(side);
    let mut corners = Vec::new();
    while let Some(top) = open.iter().position(|open| *open) {
        let row = top as u32 / side;
        let y = place(first(1, row), extent[1], piece);
        // Самая левая открытая клетка среди строк, которые этот кусок накроет целиком.
        let rows = (row..side)
            .take_while(|row| is_inside(y, [first(1, *row), last(1, *row)], extent[1], piece));
        let rows: Vec<u32> = rows.collect();
        let is_open = |column: &u32| rows.iter().any(|row| open[(row * side + column) as usize]);
        let Some(column) = (0..side).find(is_open) else {
            open[top] = false;
            continue;
        };
        let x = place(first(0, column), extent[0], piece);
        let mut is_useful = false;
        for row in &rows {
            for column in column..side {
                if !is_inside(x, [first(0, column), last(0, column)], extent[0], piece) {
                    break;
                }
                let cell = &mut open[(row * side + column) as usize];
                is_useful |= *cell;
                *cell = false;
            }
        }
        // Клетка крупнее середины куска не поместится никуда: оставляем её этому куску и идём дальше.
        if !is_useful {
            open[top] = false;
        }
        corners.push([x, y]);
    }
    corners
}

/// Где начать кусок, чтобы точка `at` попала за его поле, а сам он по возможности не вышел за кадр.
fn place(at: u32, extent: u32, piece: u32) -> u32 {
    at.saturating_sub(MARGIN).min(extent.saturating_sub(piece))
}

/// Видит ли кусок эти точки уверенно. У края кадра поля не нужны: за ним ничего нет.
fn is_inside(start: u32, [first, last]: [u32; 2], extent: u32, piece: u32) -> bool {
    let from = if start == 0 { 0 } else { start + MARGIN };
    let to = if start + piece >= extent {
        extent
    } else {
        start + piece - MARGIN
    };
    first >= from && last <= to
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: u32 = 256;

    fn words(is_open: impl Fn(u32, u32) -> bool) -> Vec<u32> {
        let mut words = vec![0; (SIDE * SIDE / 16) as usize];
        for place in 0..SIDE * SIDE {
            let state = u32::from(is_open(place % SIDE, place / SIDE));
            words[(place / 16) as usize] |= state << (place % 16 * 2);
        }
        words
    }

    /// Каждая открытая клетка лежит в середине хотя бы одного куска.
    fn check(frame: Size, is_open: impl Fn(u32, u32) -> bool) -> usize {
        let words = words(&is_open);
        let cells = Cells {
            side: SIDE,
            words: &words,
        };
        let corners = pieces(&cells, frame, 512);
        for (column, row) in (0..SIDE).flat_map(|row| (0..SIDE).map(move |column| (column, row))) {
            if !is_open(column, row) {
                continue;
            }
            let covers = |[x, y]: &[u32; 2]| {
                let spot = |cell: u32, extent: u32| {
                    [cell * extent / SIDE, ((cell + 1) * extent).div_ceil(SIDE)]
                };
                is_inside(*x, spot(column, frame.width), frame.width, 512)
                    && is_inside(*y, spot(row, frame.height), frame.height, 512)
            };
            assert!(corners.iter().any(covers), "клетка {column}, {row}");
        }
        corners.len()
    }

    #[test]
    fn every_open_cell_is_seen_by_some_piece() {
        let full = Size {
            width: 1920,
            height: 1080,
        };
        assert_eq!(check(full, |_, _| false), 0, "края нет, и считать нечего");
        assert_eq!(check(full, |x, y| x == 100 && y == 90), 1);
        let ring = |x: u32, y: u32| {
            let far = (f64::from(x) - 128.0).hypot(f64::from(y) - 128.0);
            (80.0..90.0).contains(&far)
        };
        assert!(check(full, ring) <= 10);
        assert!(check(full, |_, _| true) <= 18);
        // Кадр меньше куска, вертикальный кадр и углы.
        let small = Size {
            width: 640,
            height: 360,
        };
        assert_eq!(check(small, |_, _| true), 2);
        let tall = Size {
            width: 1080,
            height: 1920,
        };
        check(tall, ring);
        check(tall, |x, y| {
            [x, y].iter().all(|at| [0, SIDE - 1].contains(at))
        });
    }
}
