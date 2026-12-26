//! Растеризация значка в маску покрытия по физическим пикселям.
//!
//! Токенизатор линий egui сам сдвигает горизонтали и по-своему сглаживает концы, и на мелком
//! значке это видно. Поэтому значок рисуется здесь: покрытие пикселя — доля его точек, попавших
//! в линию с круглыми концами и стыками.

use crate::glyph::{FIELD, Finish, Glyph, Icon, Pt, field_pixels, mask_pixels};
use crate::pixel_fit::PixelFit;

/// Число выборок на пиксель по каждой оси.
const SAMPLES: usize = 8;

/// Пустые пиксели вокруг поля: сюда выходит край утолщённой линии.
pub(crate) const PAD_PIXELS: usize = 1;

/// Толщина линии на поле 24×24, для которой нарисован набор.
const STROKE: f32 = 2.0;

/// Тоньше линия на мелком значке не бывает, в точках: иначе он бледнее подписи рядом.
const THINNEST_STROKE: f32 = 1.25;

/// Маска покрытия: квадрат, значения 0–255 по строкам сверху вниз.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    /// Сторона в физических пикселях.
    pub side: usize,
    pub alpha: Vec<u8>,
}

impl Icon {
    /// Маска значка размером `size` точек.
    pub fn rasterize(&self, size: f32, pixels_per_point: f32) -> Mask {
        let field = field_pixels(size, pixels_per_point) as f32;
        let half = (STROKE * field / FIELD).max(THINNEST_STROKE * pixels_per_point) / 2.0;
        let shape = Shape {
            segments: pixel_segments(self.glyph, &PixelFit::new(self.glyph, field, half)),
            half,
            finish: self.finish,
        };
        let side = mask_pixels(size, pixels_per_point);
        let alpha = (0..side * side)
            .map(|index| shape.coverage((index % side) as f32, (index / side) as f32))
            .collect();
        Mask { side, alpha }
    }
}

/// Отрезок в пикселях маски и номер ломаной, из которой он взят.
struct Segment {
    contour: usize,
    from: Pt,
    to: Pt,
}

fn pixel_segments(glyph: &Glyph, fit: &PixelFit) -> Vec<Segment> {
    let place = |point: Pt| {
        let (x, y) = fit.place(point);
        let pad = PAD_PIXELS as f32;
        (x + pad, y + pad)
    };
    glyph
        .contours
        .iter()
        .enumerate()
        .flat_map(|(contour, line)| {
            line.segments().map(move |(from, to)| Segment {
                contour,
                from: place(from),
                to: place(to),
            })
        })
        .collect()
}

struct Shape {
    segments: Vec<Segment>,
    /// Половина толщины линии в пикселях.
    half: f32,
    finish: Finish,
}

impl Shape {
    /// Покрытие пикселя с левым верхним углом `(left, top)`.
    fn coverage(&self, left: f32, top: f32) -> u8 {
        let center = (left + 0.5, top + 0.5);
        // Дальше полудиагонали пикселя от линии ни одна его точка в неё не попадёт.
        let reach = self.half + std::f32::consts::FRAC_1_SQRT_2;
        let near: Vec<&Segment> = self
            .segments
            .iter()
            .filter(|segment| segment.is_within(reach, center))
            .collect();
        if near.is_empty() && self.finish == Finish::Outline {
            return 0;
        }
        let step = 1.0 / SAMPLES as f32;
        let hits = (0..SAMPLES * SAMPLES)
            .filter(|index| {
                let x = left + ((index % SAMPLES) as f32 + 0.5) * step;
                let y = top + ((index / SAMPLES) as f32 + 0.5) * step;
                near.iter()
                    .any(|segment| segment.is_within(self.half, (x, y)))
                    || (self.finish == Finish::Filled && self.is_inside((x, y)))
            })
            .count();
        (hits as f32 / (SAMPLES * SAMPLES) as f32 * 255.0).round() as u8
    }

    /// Лежит ли точка внутри хотя бы одной ломаной; незамкнутая считается замкнутой.
    fn is_inside(&self, point: Pt) -> bool {
        self.segments
            .chunk_by(|one, other| one.contour == other.contour)
            .any(|contour| {
                let closing = Segment {
                    contour: contour[0].contour,
                    from: contour[contour.len() - 1].to,
                    to: contour[0].from,
                };
                let crossings = contour
                    .iter()
                    .chain([&closing])
                    .filter(|segment| segment.is_crossed_by_ray_from(point))
                    .count();
                crossings % 2 == 1
            })
    }
}

impl Segment {
    fn is_within(&self, distance: f32, point: Pt) -> bool {
        let (dx, dy) = (self.to.0 - self.from.0, self.to.1 - self.from.1);
        let (px, py) = (point.0 - self.from.0, point.1 - self.from.1);
        let length_squared = dx * dx + dy * dy;
        let along = if length_squared > 0.0 {
            ((px * dx + py * dy) / length_squared).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (away_x, away_y) = (px - along * dx, py - along * dy);
        away_x * away_x + away_y * away_y <= distance * distance
    }

    /// Пересекает ли отрезок луч, идущий из точки вправо.
    fn is_crossed_by_ray_from(&self, (x, y): Pt) -> bool {
        let ((from_x, from_y), (to_x, to_y)) = (self.from, self.to);
        (from_y > y) != (to_y > y) && x < (to_x - from_x) * (y - from_y) / (to_y - from_y) + from_x
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glyph::Contour;

    fn at(mask: &Mask, x: usize, y: usize) -> u8 {
        mask.alpha[(y + PAD_PIXELS) * mask.side + x + PAD_PIXELS]
    }

    /// Квадрат от 6 до 18 с выемкой справа до середины.
    static NOTCHED: Glyph = Glyph {
        name: "test-notched",
        contours: &[Contour::Closed(&[
            (6.0, 6.0),
            (18.0, 6.0),
            (12.0, 12.0),
            (18.0, 18.0),
            (6.0, 18.0),
        ])],
    };

    static DOT: Glyph = Glyph {
        name: "test-dot",
        contours: &[Contour::Open(&[(12.0, 12.0)])],
    };

    #[test]
    fn line_covers_exactly_its_width() {
        // В масштабе один к одному линия толщиной 2 занимает два ряда пикселей.
        let mask = Icon::outline(&NOTCHED).rasterize(FIELD, 1.0);
        assert_eq!(
            [4, 5, 6, 7].map(|x| at(&mask, x, 12)),
            [0, 255, 255, 0],
            "левая сторона идёт по x = 6"
        );
    }

    #[test]
    fn filled_icon_paints_the_inside_and_keeps_the_notch() {
        let outline = Icon::outline(&NOTCHED).rasterize(FIELD, 1.0);
        let filled = Icon::filled(&NOTCHED).rasterize(FIELD, 1.0);
        assert_eq!((at(&outline, 9, 12), at(&filled, 9, 12)), (0, 255));
        assert_eq!(at(&filled, 17, 12), 0, "выемка пуста");
        assert!(filled.alpha.iter().zip(&outline.alpha).all(|(f, o)| f >= o));
    }

    #[test]
    fn ends_and_lone_points_are_round() {
        let mask = Icon::outline(&DOT).rasterize(FIELD, 4.0);
        let covered: f32 = mask.alpha.iter().map(|&value| f32::from(value)).sum();
        let area = covered / 255.0 / 16.0;
        // Точка — круг радиусом 1.
        assert!((area - std::f32::consts::PI).abs() < 0.05, "{area}");
    }

    #[test]
    fn small_icon_keeps_a_visible_line() {
        for scale in [1.0, 1.25, 1.5] {
            let mask = Icon::outline(&NOTCHED).rasterize(12.0, scale);
            let middle = field_pixels(12.0, scale) / 4 + PAD_PIXELS;
            let row = mask.side * (mask.side / 2);
            let line: f32 = mask.alpha[row..row + middle + 2]
                .iter()
                .map(|&value| f32::from(value) / 255.0)
                .sum();
            let points = line / scale;
            assert!((points - THINNEST_STROKE).abs() < 0.15, "{scale}: {points}");
        }
    }

    #[test]
    fn empty_glyph_is_transparent() {
        static EMPTY: Glyph = Glyph {
            name: "test-empty",
            contours: &[],
        };
        for icon in [Icon::outline(&EMPTY), Icon::filled(&EMPTY)] {
            assert!(icon.rasterize(16.0, 1.0).alpha.iter().all(|&a| a == 0));
        }
    }
}
