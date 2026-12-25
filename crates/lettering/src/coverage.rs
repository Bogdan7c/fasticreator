//! Маленькая картинка текста без видеокарты: название шрифта в списке, плитка стиля.
use crate::{outline::Outlines, typeset::Typeset};

/// Насколько закрыт буквами каждый пиксель: от 0 до 1, строка за строкой сверху вниз.
#[derive(Clone, Debug, PartialEq)]
pub struct Coverage {
    pub width: usize,
    pub height: usize,
    pub levels: Vec<f32>,
}

impl Coverage {
    /// `scale` — пикселей в единице текста, `origin` — где в картинке начало полосы набора.
    pub fn of(
        set: &Typeset,
        outlines: &mut Outlines,
        (width, height): (usize, usize),
        scale: f32,
        origin: [f32; 2],
    ) -> Self {
        let mut canvas = Canvas {
            width,
            height,
            // Последний столбец принимает то, что лежит правее картинки.
            changes: vec![0.0; (width + 1) * height],
        };
        for glyph in &set.glyphs {
            let size = glyph.size * scale;
            let contour = outlines.contour(&set.faces[glyph.face], glyph.glyph, size);
            let place = |x: f32, y: f32| {
                [
                    origin[0] + glyph.x * scale + x * size,
                    origin[1] + glyph.baseline * scale + y * size,
                ]
            };
            for [x0, y0, x1, y1] in &contour.segments {
                canvas.edge(place(*x0, *y0), place(*x1, *y1));
            }
        }
        canvas.finish()
    }
}

/// Каждый край буквы записывает, на сколько меняется заливка правее него; сумма вдоль строки
/// даёт точное покрытие пикселя.
struct Canvas {
    width: usize,
    height: usize,
    changes: Vec<f32>,
}

impl Canvas {
    fn edge(&mut self, from: [f32; 2], to: [f32; 2]) {
        if from[1] == to[1] {
            return;
        }
        let (direction, top, bottom) = if from[1] < to[1] {
            (1.0, from, to)
        } else {
            (-1.0, to, from)
        };
        let slope = (bottom[0] - top[0]) / (bottom[1] - top[1]);
        let last_row = bottom[1].ceil().clamp(0.0, self.height as f32) as usize;
        for row in top[1].max(0.0) as usize..last_row {
            let upper = top[1].max(row as f32);
            let lower = bottom[1].min(row as f32 + 1.0);
            if lower > upper {
                let x = |y: f32| top[0] + (y - top[1]) * slope;
                self.row_edge(row, x(upper), x(lower), direction * (lower - upper));
            }
        }
    }

    /// Край внутри одной строки пикселей: закрывает `amount` её высоты правее себя.
    fn row_edge(&mut self, row: usize, x0: f32, x1: f32, amount: f32) {
        let limit = self.width as f32;
        let (left, right) = (x0.min(x1).clamp(0.0, limit), x0.max(x1).clamp(0.0, limit));
        let start = row * (self.width + 1);
        let (first, last) = (left as usize, right as usize);
        let whole = (right - left).max(1e-6);
        // Доля края, лежащая левее `x`, вместе с площадью между ним и `x`.
        let covered_until = |x: f32| {
            let inside = (x.min(right) - left).max(0.0);
            inside * inside / (2.0 * whole) + (x - right).max(0.0)
        };
        let mut before = 0.0;
        let mut previous = 0.0;
        for column in first..=(last + 1).min(self.width) {
            // Площадь столбца под краем; разность с предыдущим — изменение заливки.
            let area = covered_until(column as f32 + 1.0) - before;
            before += area;
            self.changes[start + column] += amount * (area - previous);
            previous = area;
        }
    }

    fn finish(self) -> Coverage {
        let mut levels = Vec::with_capacity(self.width * self.height);
        for row in self.changes.chunks(self.width + 1) {
            let mut sum = 0.0f32;
            levels.extend(row[..self.width].iter().map(|change| {
                sum += change;
                sum.abs().min(1.0)
            }));
        }
        Coverage {
            width: self.width,
            height: self.height,
            levels,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Alignment, DEFAULT_FAMILY, Fonts, LetterStyle, Room, TextBlock};

    fn canvas(edges: &[[f32; 4]]) -> Coverage {
        let mut canvas = Canvas {
            width: 6,
            height: 4,
            changes: vec![0.0; 7 * 4],
        };
        for [x0, y0, x1, y1] in edges {
            canvas.edge([*x0, *y0], [*x1, *y1]);
        }
        canvas.finish()
    }

    #[test]
    fn a_rectangle_covers_exactly_its_pixels() {
        let shot = canvas(&[[1.5, 1.0, 1.5, 3.0], [4.0, 3.0, 4.0, 1.0]]);
        assert_eq!(shot.levels[..6], [0.0; 6]);
        assert_eq!(shot.levels[6..12], [0.0, 0.5, 1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_slanted_edge_keeps_the_area() {
        // Треугольник с катетами 4 и 4, половина его площади — 8.
        let shot = canvas(&[[0.0, 0.0, 4.0, 4.0], [0.0, 4.0, 0.0, 0.0]]);
        let area: f32 = shot.levels.iter().sum();
        assert!((area - 8.0).abs() < 1e-3, "{area}");
    }

    #[test]
    fn letters_outside_the_picture_are_cut_and_do_not_smear() {
        let set = Fonts::new().typeset(&TextBlock {
            text: "HHHHHHHH".to_owned(),
            style: LetterStyle {
                family: DEFAULT_FAMILY.to_owned(),
                weight: 700,
                italic: false,
                size: 20.0,
                spacing: 0.0,
            },
            parts: Vec::new(),
            alignment: Alignment::Left,
            line_spacing: 1.0,
            room: Room::Wrap(1000.0),
            digits: crate::Digits::AsDrawn,
        });
        let shot = Coverage::of(&set, &mut Outlines::default(), (40, 30), 1.0, [-10.0, 2.0]);
        assert!(shot.levels.iter().any(|level| *level > 0.99));
        // Выше и ниже букв пусто во всю ширину.
        assert!(shot.levels[..40 * 4].iter().all(|level| *level < 1e-3));
        assert!(shot.levels[40 * 27..].iter().all(|level| *level < 1e-3));
    }
}
