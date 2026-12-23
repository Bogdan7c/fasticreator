//! Участок кадра: какие клетки рельефа ему принадлежат.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Patch {
    pub(super) width: usize,
    pub(super) cells: Vec<bool>,
}

impl Patch {
    pub(super) fn count(&self) -> usize {
        self.cells.iter().filter(|cell| **cell).count()
    }

    /// Номера клеток участка.
    pub(super) fn indices(&self) -> impl Iterator<Item = usize> {
        let cells = self.cells.iter().enumerate();
        cells.filter_map(|(index, is_inside)| is_inside.then_some(index))
    }

    /// Без тонких перемычек и отдельных точек: остаётся лишь то, куда помещается квадрат 3 × 3.
    pub(super) fn opened(&self) -> Self {
        let cells = 0..self.cells.len();
        let shrunk = Self {
            width: self.width,
            cells: cells
                .clone()
                .map(|cell| !self.touches(cell, false))
                .collect(),
        };
        Self {
            width: self.width,
            cells: cells.map(|cell| shrunk.touches(cell, true)).collect(),
        }
    }

    /// Есть ли в квадрате 3 × 3 вокруг клетки хоть одна такая. За краем кадра клеток нет.
    fn touches(&self, cell: usize, sought: bool) -> bool {
        let height = self.cells.len() / self.width;
        let (column, row) = (cell % self.width, cell / self.width);
        let mut rows = row.saturating_sub(1)..(row + 2).min(height);
        let columns = column.saturating_sub(1)..(column + 2).min(self.width);
        rows.any(|row| {
            let line = &self.cells[row * self.width..][..self.width];
            line[columns.clone()].contains(&sought)
        })
    }

    /// Связный кусок вокруг клетки. `None` — сама она участку не принадлежит.
    pub(super) fn around(&self, cell: usize) -> Option<Self> {
        if !self.cells[cell] {
            return None;
        }
        let mut cells = vec![false; self.cells.len()];
        cells[cell] = true;
        let mut waiting = vec![cell];
        while let Some(cell) = waiting.pop() {
            let column = cell % self.width;
            let sides = [
                cell.checked_sub(self.width),
                Some(cell + self.width).filter(|below| *below < cells.len()),
                (column > 0).then(|| cell - 1),
                (column + 1 < self.width).then_some(cell + 1),
            ];
            for side in sides.into_iter().flatten() {
                if self.cells[side] && !cells[side] {
                    cells[side] = true;
                    waiting.push(side);
                }
            }
        }
        Some(Self {
            width: self.width,
            cells,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(rows: &[&str]) -> Patch {
        let cells = rows.iter().flat_map(|row| row.chars().map(|it| it == '#'));
        Patch {
            width: rows[0].len(),
            cells: cells.collect(),
        }
    }

    #[test]
    fn a_thin_bridge_does_not_join_two_things() {
        let both = patch(&["###....###", "##########", "###....###"]);
        let left = patch(&["###.......", "###.......", "###......."]);
        assert_eq!(both.opened().around(0), Some(left));
        assert_eq!(both.around(0).unwrap().count(), both.count());
        assert_eq!(both.around(4), None);
    }
}
