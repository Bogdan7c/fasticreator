//! Подгонка прямых линий значка под сетку физических пикселей.
//!
//! На мелком значке линия толщиной в полтора пикселя, попавшая между рядами, выходит двумя серыми
//! полосами, а соседняя такая же — одной яркой. Поэтому горизонтали и вертикали сдвигаются
//! меньше чем на полпикселя, чтобы внешний край каждой лёг ровно на границу пикселя, а всё, что
//! между ними, едет следом. Симметричный значок остаётся симметричным.

use crate::glyph::{FIELD, Glyph, Pt};

/// Короче этого, в клетках поля, отрезок — часть скругления или точка, а не линия.
const SHORTEST_LINE: f32 = 2.0;
const STRAIGHT: f32 = 1e-3;

/// Перевод точек поля в пиксели.
pub(crate) struct PixelFit {
    columns: Axis,
    rows: Axis,
}

impl PixelFit {
    /// `side` — сторона поля, `half` — половина толщины линии, всё в пикселях.
    pub(crate) fn new(glyph: &Glyph, side: f32, half: f32) -> Self {
        let (mut columns, mut rows) = (Vec::new(), Vec::new());
        for (from, to) in glyph.contours.iter().flat_map(|line| line.segments()) {
            let (width, height) = ((to.0 - from.0).abs(), (to.1 - from.1).abs());
            if width < STRAIGHT && height >= SHORTEST_LINE {
                columns.push(from.0);
            }
            if height < STRAIGHT && width >= SHORTEST_LINE {
                rows.push(from.1);
            }
        }
        Self {
            columns: Axis::new(columns, side, half),
            rows: Axis::new(rows, side, half),
        }
    }

    pub(crate) fn place(&self, (x, y): Pt) -> Pt {
        (self.columns.place(x), self.rows.place(y))
    }
}

struct Axis {
    scale: f32,
    /// Линии по возрастанию: где она в пикселях и куда её сдвинуть.
    stops: Vec<(f32, f32)>,
}

impl Axis {
    fn new(mut lines: Vec<f32>, side: f32, half: f32) -> Self {
        lines.sort_by(f32::total_cmp);
        lines.dedup_by(|one, other| (*one - *other).abs() < STRAIGHT);
        let scale = side / FIELD;
        // Край ровно посередине пикселя в обеих половинах уходит наружу, что бы ни дало округление.
        let snapped = |edge: f32| (edge - STRAIGHT).round() + half;
        let stops = lines
            .into_iter()
            .map(|line| {
                let at = line * scale;
                // Внешний край: у правой половины — правый, иначе половины разошлись бы.
                let fitted = if line > FIELD / 2.0 {
                    side - snapped(side - at - half)
                } else {
                    snapped(at - half)
                };
                (at, fitted)
            })
            .collect();
        Self { scale, stops }
    }

    fn place(&self, value: f32) -> f32 {
        let at = value * self.scale;
        let after = self.stops.partition_point(|&(from, _)| from < at);
        let shift = |&(from, to): &(f32, f32)| to - from;
        match (
            after.checked_sub(1).map(|i| &self.stops[i]),
            self.stops.get(after),
        ) {
            (Some(left), Some(right)) => {
                let along = (at - left.0) / (right.0 - left.0);
                at + shift(left) * (1.0 - along) + shift(right) * along
            }
            (Some(only), None) | (None, Some(only)) => at + shift(only),
            (None, None) => at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glyph::Contour;

    /// Рамка, крест посередине и косая черта.
    static WINDOW: Glyph = Glyph {
        name: "test-window",
        contours: &[
            Contour::Closed(&[(4.0, 3.0), (20.0, 3.0), (20.0, 21.0), (4.0, 21.0)]),
            Contour::Open(&[(12.0, 3.0), (12.0, 21.0)]),
            Contour::Open(&[(7.0, 5.0), (17.0, 15.0)]),
        ],
    };

    #[test]
    fn outer_edges_land_on_pixels_and_halves_stay_equal() {
        for side in 12..=48_u8 {
            let side = f32::from(side);
            let half = (side / FIELD).max(0.625);
            let fit = PixelFit::new(&WINDOW, side, half);
            let left = fit.place((4.0, 3.0));
            let right = fit.place((20.0, 21.0));
            for edge in [left.0 - half, left.1 - half, right.0 + half, right.1 + half] {
                assert!((edge - edge.round()).abs() < 1e-3, "{side}: {edge}");
            }
            assert!((left.0 + right.0 - side).abs() < 1e-3, "{side}: перекос");
        }
    }

    #[test]
    fn nothing_moves_further_than_half_a_pixel_or_changes_order() {
        for side in 12..=48_u8 {
            let side = f32::from(side);
            let fit = PixelFit::new(&WINDOW, side, 0.7);
            let mut last = f32::NEG_INFINITY;
            for step in 0..=240_u8 {
                let value = f32::from(step) / 10.0;
                let (x, _) = fit.place((value, 0.0));
                assert!((x - value * side / FIELD).abs() <= 0.501);
                assert!(x >= last, "{side}: порядок точек нарушен у {value}");
                last = x;
            }
        }
    }

    #[test]
    fn glyph_without_straight_lines_keeps_its_place() {
        static SLASH: Glyph = Glyph {
            name: "test-slash",
            contours: &[Contour::Open(&[(5.0, 5.0), (19.0, 19.0)])],
        };
        let fit = PixelFit::new(&SLASH, 16.0, 0.7);
        assert_eq!(fit.place((6.0, 12.0)), (4.0, 8.0));
    }
}
