//! Сетка: насколько сдвинут каждый её узел.
use super::mix_all;

/// Узлы идут строками сверху вниз. Сдвиг — в долях сторон картинки или другого поля.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    columns: usize,
    shifts: Vec<[f32; 2]>,
}

essence::essence! {
    struct Grid { columns, shifts }
}

impl Grid {
    pub const FEWEST: usize = 2;
    pub const MOST: usize = 12;

    /// `None` — узлов не столько, сторона вне 2…12 либо это не числа.
    pub fn new([columns, rows]: [usize; 2], shifts: Vec<[f32; 2]>) -> Option<Self> {
        let is_side = |side: usize| (Self::FEWEST..=Self::MOST).contains(&side);
        let is_fitting = is_side(columns)
            && is_side(rows)
            && shifts.len() == columns * rows
            && shifts.iter().flatten().all(|part| part.is_finite());
        is_fitting.then_some(Self { columns, shifts })
    }

    /// Ничего не сдвинуто.
    pub(crate) fn at_rest(size: [usize; 2]) -> Option<Self> {
        Self::new(size, vec![[0.0; 2]; size[0].checked_mul(size[1])?])
    }

    /// Столбцы и строки.
    pub fn size(&self) -> [usize; 2] {
        [self.columns, self.shifts.len() / self.columns]
    }

    pub fn shifts(&self) -> &[[f32; 2]] {
        &self.shifts
    }

    /// Сетка, у которой узел `index` сдвинут иначе. `None` — такого узла нет или это не числа.
    pub fn with_shift(&self, index: usize, shift: [f32; 2]) -> Option<Self> {
        let mut shifts = self.shifts.clone();
        *shifts.get_mut(index)? = shift;
        Self::new(self.size(), shifts)
    }

    pub(crate) fn with_shifts(mut self, change: impl Fn(f32) -> f32) -> Self {
        for part in self.shifts.iter_mut().flatten() {
            *part = change(*part);
        }
        self
    }

    /// Сетки разного размера не смешиваются: узлам не с чем сойтись.
    pub(crate) fn blended(&self, next: &Self, progress: f32) -> Self {
        if self.size() != next.size() {
            return self.clone();
        }
        let pairs = self.shifts.iter().zip(&next.shifts);
        let shifts = pairs.map(|(from, to)| mix_all(*from, *to, progress));
        Self {
            columns: self.columns,
            shifts: shifts.collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_knows_its_size_and_moves_one_node() {
        let rest = Grid::at_rest([4, 3]).unwrap();
        assert_eq!(rest.size(), [4, 3]);
        let moved = rest.with_shift(5, [0.2, -0.4]).unwrap();
        assert_eq!(moved.shifts()[5], [0.2, -0.4]);
        assert_eq!(rest.blended(&moved, 0.5).shifts()[5], [0.1, -0.2]);
        assert_eq!(rest.with_shift(12, [0.0; 2]), None);
        assert_eq!(rest.with_shift(0, [f32::NAN, 0.0]), None);
        assert_eq!(Grid::at_rest([1, 3]), None);
        assert_eq!(Grid::at_rest([13, 3]), None);
        assert_eq!(Grid::new([2, 2], vec![[0.0; 2]; 3]), None);
        let other = Grid::at_rest([3, 4]).unwrap();
        assert_eq!(moved.blended(&other, 0.5), moved);
    }
}
