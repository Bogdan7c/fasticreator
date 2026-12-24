//! Очертания предмета в одном кадре: какие точки ему принадлежат.
//!
//! Видеокарта присылает их битами, по [`POINTS_IN_NUMBER`] точек в числе: весь ответ занимает
//! 16 КБ, а сам кадр на процессор не попадает.

/// Столько двоичных разрядов обычное число хранит без потерь с запасом.
pub(super) const POINTS_IN_NUMBER: u32 = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Silhouette {
    /// Точек в стороне квадрата, который накрывает весь кадр.
    side: u32,
    words: Vec<u16>,
    is_sound: bool,
}

/// Где предмет и сколько места занимает. Всё в долях сторон кадра.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    pub center: [f64; 2],
    /// Доля площади кадра.
    pub area: f64,
}

impl Silhouette {
    /// `None` — чисел не столько, сколько нужно квадрату с такой стороной.
    pub fn read(side: u32, numbers: &[f32]) -> Option<Self> {
        let is_whole =
            numbers.len() as u64 * u64::from(POINTS_IN_NUMBER) == u64::from(side) * u64::from(side);
        // Шейдер пишет целые числа. Больше шестнадцати разрядов — среди точек были не числа.
        let is_sound = numbers
            .iter()
            .all(|number| (0.0..=f32::from(u16::MAX)).contains(number));
        let words = numbers.iter().map(|number| *number as u16).collect();
        is_whole.then_some(Self {
            side,
            words,
            is_sound,
        })
    }

    /// Очертания из клеток, про которые `is_own` говорит «да»: сначала столбец, потом строка.
    ///
    /// # Panics
    /// Сторона не кратна [`POINTS_IN_NUMBER`]: таких очертаний сеть не отдаёт.
    pub fn from_cells(side: u32, is_own: impl Fn(u32, u32) -> bool) -> Self {
        assert!(side.is_multiple_of(POINTS_IN_NUMBER), "сторона {side}");
        let bit = |place: u32| u16::from(is_own(place % side, place / side));
        let word = |word: u32| {
            let places =
                (0..POINTS_IN_NUMBER).map(|place| (place, word * POINTS_IN_NUMBER + place));
            places.fold(0, |sum, (number, place)| sum | bit(place) << number)
        };
        Self {
            side,
            words: (0..side * side / POINTS_IN_NUMBER).map(word).collect(),
            is_sound: true,
        }
    }

    /// Все точки ответа — числа. Испорченный ответ значит, что испорчена и память о предмете, а с
    /// ней все следующие ответы: верить сети снова можно только после новой рамки.
    pub const fn is_sound(&self) -> bool {
        self.is_sound
    }

    /// Клеток в стороне.
    pub const fn side(&self) -> u32 {
        self.side
    }

    /// Принадлежит ли клетка предмету. За краем кадра его нет.
    pub fn has_cell(&self, column: u32, row: u32) -> bool {
        column < self.side && row < self.side && self.has(column, row)
    }

    fn has(&self, column: u32, row: u32) -> bool {
        let place = row * self.side + column;
        let word = self.words[(place / POINTS_IN_NUMBER) as usize];
        word >> (place % POINTS_IN_NUMBER) & 1 == 1
    }

    /// Лежит ли на предмете точка, заданная в долях сторон кадра.
    pub fn contains(&self, point: [f64; 2]) -> bool {
        if !point.iter().all(|share| (0.0..1.0).contains(share)) {
            return false;
        }
        let [column, row] = point.map(|share| (share * f64::from(self.side)) as u32);
        self.has(column, row)
    }

    /// Доля точек предмета, для которых верно `rule`. Точка задана в долях сторон кадра.
    pub fn share_where(&self, rule: impl Fn([f64; 2]) -> bool) -> f64 {
        let side = f64::from(self.side);
        let (mut fitting, mut count) = (0_u32, 0_u32);
        for row in 0..self.side {
            for column in (0..self.side).filter(|column| self.has(*column, row)) {
                count += 1;
                let middle = [column, row].map(|place| (f64::from(place) + 0.5) / side);
                fitting += u32::from(rule(middle));
            }
        }
        f64::from(fitting) / f64::from(count.max(1))
    }

    /// Рамка вокруг предмета: левый, верхний, правый и нижний край в долях кадра. `None` — предмета нет.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        let mut sides = [u32::MAX, u32::MAX, 0, 0];
        for row in 0..self.side {
            for column in (0..self.side).filter(|column| self.has(*column, row)) {
                let [left, top, right, bottom] = sides;
                sides = [
                    left.min(column),
                    top.min(row),
                    right.max(column + 1),
                    bottom.max(row + 1),
                ];
            }
        }
        (sides[2] > 0).then(|| sides.map(|side| side as f32 / self.side as f32))
    }

    /// `None` — предмету не принадлежит ни одна точка.
    pub fn extent(&self) -> Option<Extent> {
        let mut sums = [0_u64; 2];
        let mut count = 0_u64;
        for row in 0..self.side {
            for column in (0..self.side).filter(|column| self.has(*column, row)) {
                sums[0] += u64::from(column);
                sums[1] += u64::from(row);
                count += 1;
            }
        }
        let side = f64::from(self.side);
        (count > 0).then(|| Extent {
            center: sums.map(|sum| (sum as f64 / count as f64 + 0.5) / side),
            area: count as f64 / (side * side),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_become_a_place_and_a_size() {
        // Квадрат 8 × 8; предмет — точки 2..4 строк 4..8.
        let mut numbers = [0.0; 4];
        numbers[2] = f32::from(0b0000_1100_0000_1100_u16);
        numbers[3] = numbers[2];
        let shape = Silhouette::read(8, &numbers).unwrap();
        let extent = shape.extent().unwrap();
        assert_eq!(extent.center, [3.0 / 8.0, 6.0 / 8.0]);
        assert_eq!(extent.area, 8.0 / 64.0);
        assert_eq!(shape.bounds(), Some([0.25, 0.5, 0.5, 1.0]));
        assert_eq!(shape.share_where(|[_, y]| y < 0.75), 0.5);
        assert!(shape.contains([0.3, 0.6]) && !shape.contains([0.6, 0.6]));
        assert!(!shape.contains([-0.1, 0.6]) && !shape.contains([0.3, 1.0]));
    }

    #[test]
    fn nothing_has_no_place() {
        let empty = Silhouette::read(8, &[0.0; 4]).unwrap();
        assert_eq!(empty.extent(), None);
        assert_eq!(empty.bounds(), None);
        assert_eq!(Silhouette::read(8, &[0.0; 5]), None);
    }

    #[test]
    fn a_spoiled_answer_is_not_an_empty_one() {
        let read = |number| Silhouette::read(8, &[0.0, 7.0, number, 0.0]).unwrap();
        assert!(read(0.0).is_sound() && read(65535.0).is_sound());
        assert!(!read(65536.0).is_sound() && !read(f32::NAN).is_sound());
    }
}
