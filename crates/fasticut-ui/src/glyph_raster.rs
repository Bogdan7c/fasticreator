//! Растеризация значка в маску покрытия: точная геометрия вместо токенизатора egui.
//!
//! Токенизатор линий egui сам привязывает горизонтали к пикселям, вытягивает концы на полпикселя
//! и сглаживает края по-своему. Для сверки с эталоном по пикселям это мешает, поэтому значок
//! один раз рисуется сюда, в массив покрытия, а на экран выходит готовой картинкой. Геометрия
//! при этом остаётся векторной: при другом масштабе маска строится заново в нужном разрешении.
//!
//! Покрытие считается выборкой `SAMPLES × SAMPLES` точек на пиксель, то есть как усреднение по
//! пикселю (box filter). Так же считает подгонка штрихов в `tools/icon-fit`, поэтому то, что
//! подогнано под эталон, на экране выглядит так же.

use crate::glyph::{Glyph, Part, Pt};

/// Число выборок на пиксель по каждой оси.
const SAMPLES: usize = 5;

/// Запас вокруг рамки значка в точках: штрихи у края и сглаживание выходят за рамку.
pub const FRAME_PAD_POINTS: f32 = 2.0;

/// Угловой шаг, которым дуга разбивается на отрезки, в градусах.
const ARC_STEP_DEGREES: f32 = 6.0;

/// Маска покрытия значка: значения 0–255 по строкам сверху вниз.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    /// Ширина маски в физических пикселях.
    pub width: usize,
    /// Высота маски в физических пикселях.
    pub height: usize,
    /// Покрытие каждого пикселя.
    pub alpha: Vec<u8>,
    /// Запас вокруг рамки значка в физических пикселях (целое число: рамка стоит на сетке).
    pub pad_pixels: usize,
}

/// Размер запаса в физических пикселях для данной плотности: целый, чтобы рамка стояла на сетке.
pub fn pad_pixels(pixels_per_point: f32) -> usize {
    (FRAME_PAD_POINTS * pixels_per_point).ceil() as usize
}

impl Glyph {
    /// Строит маску покрытия значка при заданной плотности пикселей.
    pub fn rasterize(&self, pixels_per_point: f32) -> Mask {
        let pad = pad_pixels(pixels_per_point);
        let width = (self.width * pixels_per_point).ceil() as usize + 2 * pad;
        let height = (self.height * pixels_per_point).ceil() as usize + 2 * pad;
        let shapes: Vec<Shape> = self
            .parts
            .iter()
            .map(|part| Shape::new(part, self.stroke))
            .collect();
        let mut alpha = vec![0u8; width * height];
        for py in 0..height {
            for px in 0..width {
                let mut covered = 0.0_f32;
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        // Точка выборки в физических пикселях, затем в точках внутри рамки значка.
                        let x = (px as f32 + (sx as f32 + 0.5) / SAMPLES as f32 - pad as f32)
                            / pixels_per_point;
                        let y = (py as f32 + (sy as f32 + 0.5) / SAMPLES as f32 - pad as f32)
                            / pixels_per_point;
                        // Формы идут по порядку: вырез стирает уже нарисованное, остальные добавляют.
                        let weight = shapes.iter().fold(0.0_f32, |value, shape| {
                            let hit = shape.weight_at(x, y);
                            if shape.erase {
                                value * (1.0 - if hit > 0.0 { 1.0 } else { 0.0 })
                            } else {
                                value.max(hit)
                            }
                        });
                        covered += weight;
                    }
                }
                let value = covered / (SAMPLES * SAMPLES) as f32;
                alpha[py * width + px] = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        Mask {
            width,
            height,
            alpha,
            pad_pixels: pad,
        }
    }
}

/// Подготовленная к выборке форма: точки уже разбиты на отрезки.
struct Shape {
    /// Как точка проверяется на попадание.
    kind: Kind,
    /// Вес покрытия внутри формы: 1 для обычной, меньше 1 для приглушённой.
    weight: f32,
    /// Форма стирает нарисованное раньше, а не добавляет к нему.
    erase: bool,
}

/// Способ проверки попадания точки в форму.
enum Kind {
    /// Обводка отрезков: половина толщины и признак скруглённых стыков.
    Stroke {
        segments: Vec<(Pt, Pt)>,
        joints: Vec<Pt>,
        half: f32,
    },
    /// Закрашенный круг.
    Disc { center: Pt, radius: f32 },
    /// Закрашенный прямоугольник со скруглением.
    Block { min: Pt, max: Pt, radius: f32 },
    /// Закрашенный многоугольник по правилу чётности.
    Polygon(Vec<Pt>),
}

impl Shape {
    /// Собирает форму из описания штриха.
    fn new(part: &Part, stroke: f32) -> Self {
        let half = stroke / 2.0;
        match *part {
            Part::Line(a, b) => Self::stroke(vec![a, b], false, false, half),
            Part::Path(points) => Self::stroke(points.to_vec(), false, true, half),
            Part::Outline(points) => Self::stroke(points.to_vec(), true, true, half),
            Part::Arc {
                center,
                radius,
                from_deg,
                to_deg,
            } => Self::stroke(
                arc_points(center, radius, from_deg, to_deg),
                false,
                false,
                half,
            ),
            Part::Ring { center, radius } => {
                Self::stroke(arc_points(center, radius, 0.0, 360.0), true, false, half)
            }
            Part::Disc { center, radius } => Self {
                kind: Kind::Disc { center, radius },
                weight: 1.0,
                erase: false,
            },
            Part::Frame { min, max, radius } => {
                Self::stroke(frame_points(min, max, radius), true, false, half)
            }
            Part::Block { min, max, radius } => Self {
                kind: Kind::Block { min, max, radius },
                weight: 1.0,
                erase: false,
            },
            Part::Fill(points) => Self {
                kind: Kind::Polygon(points.to_vec()),
                weight: 1.0,
                erase: false,
            },
            Part::Faded { alpha, part } => {
                let mut inner = Self::new(part, stroke);
                inner.weight *= alpha;
                inner
            }
            Part::Thick { width, part } => Self::new(part, width),
            Part::Cut(part) => {
                let mut inner = Self::new(part, stroke);
                inner.erase = true;
                inner
            }
        }
    }

    /// Обводка ломаной: отрезки плюс круглые стыки во внутренних вершинах, если они нужны.
    fn stroke(points: Vec<Pt>, closed: bool, joined: bool, half: f32) -> Self {
        let count = points.len();
        let last = if closed {
            count
        } else {
            count.saturating_sub(1)
        };
        let segments = (0..last)
            .map(|index| (points[index], points[(index + 1) % count]))
            .collect();
        let joints = if joined {
            let range = if closed {
                0..count
            } else {
                1..count.saturating_sub(1)
            };
            range.map(|index| points[index]).collect()
        } else {
            Vec::new()
        };
        Self {
            kind: Kind::Stroke {
                segments,
                joints,
                half,
            },
            weight: 1.0,
            erase: false,
        }
    }

    /// Вес покрытия в точке: 0 снаружи, `weight` внутри.
    fn weight_at(&self, x: f32, y: f32) -> f32 {
        let inside = match &self.kind {
            Kind::Stroke {
                segments,
                joints,
                half,
            } => {
                segments
                    .iter()
                    .any(|&(a, b)| covers_segment(a, b, *half, x, y))
                    || joints
                        .iter()
                        .any(|&center| covers_disc(center, *half, x, y))
            }
            Kind::Disc { center, radius } => covers_disc(*center, *radius, x, y),
            Kind::Block { min, max, radius } => covers_block(*min, *max, *radius, x, y),
            Kind::Polygon(points) => covers_polygon(points, x, y),
        };
        if inside { self.weight } else { 0.0 }
    }
}

/// Точка в отрезке с плоскими концами и заданной половиной толщины.
fn covers_segment(a: Pt, b: Pt, half: f32, x: f32, y: f32) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length_squared = dx * dx + dy * dy;
    if length_squared < 1e-9 {
        return covers_disc(a, half, x, y);
    }
    let (px, py) = (x - a.0, y - a.1);
    let along = (px * dx + py * dy) / length_squared;
    let across = (px * dy - py * dx).abs() / length_squared.sqrt();
    (0.0..=1.0).contains(&along) && across <= half
}

/// Точка внутри круга.
fn covers_disc(center: Pt, radius: f32, x: f32, y: f32) -> bool {
    let (dx, dy) = (x - center.0, y - center.1);
    dx * dx + dy * dy <= radius * radius
}

/// Точка внутри прямоугольника с круглыми углами.
fn covers_block(min: Pt, max: Pt, radius: f32, x: f32, y: f32) -> bool {
    if x < min.0 || x > max.0 || y < min.1 || y > max.1 {
        return false;
    }
    let radius = radius.min((max.0 - min.0) / 2.0).min((max.1 - min.1) / 2.0);
    if radius <= 0.0 {
        return true;
    }
    // В угловой зоне точка должна лежать в круге угла, вне её — достаточно прямоугольника.
    let cx = x.clamp(min.0 + radius, max.0 - radius);
    let cy = y.clamp(min.1 + radius, max.1 - radius);
    covers_disc((cx, cy), radius, x, y)
}

/// Точка внутри многоугольника по правилу чётности пересечений луча.
fn covers_polygon(points: &[Pt], x: f32, y: f32) -> bool {
    let mut inside = false;
    let count = points.len();
    for index in 0..count {
        let (x1, y1) = points[index];
        let (x2, y2) = points[(index + 1) % count];
        if (y1 > y) != (y2 > y) {
            let crossing = (x2 - x1) * (y - y1) / (y2 - y1) + x1;
            if x < crossing {
                inside = !inside;
            }
        }
    }
    inside
}

/// Точки дуги от `from_deg` до `to_deg`; шаг фиксирован, чтобы хорда не отличалась от дуги.
pub fn arc_points(center: Pt, radius: f32, from_deg: f32, to_deg: f32) -> Vec<Pt> {
    let sweep = to_deg - from_deg;
    let steps = ((sweep.abs() / ARC_STEP_DEGREES) as usize).max(6);
    (0..=steps)
        .map(|step| {
            let angle = (from_deg + sweep * step as f32 / steps as f32).to_radians();
            (
                center.0 + radius * angle.cos(),
                center.1 + radius * angle.sin(),
            )
        })
        .collect()
}

/// Контур прямоугольника: со скруглёнными углами, если радиус больше нуля.
fn frame_points(min: Pt, max: Pt, radius: f32) -> Vec<Pt> {
    let radius = radius.min((max.0 - min.0) / 2.0).min((max.1 - min.1) / 2.0);
    if radius <= 0.0 {
        return vec![min, (max.0, min.1), max, (min.0, max.1)];
    }
    let mut points = Vec::new();
    // Углы обходятся по часовой стрелке, каждый — четверть окружности.
    for (center, from) in [
        ((max.0 - radius, min.1 + radius), -90.0),
        ((max.0 - radius, max.1 - radius), 0.0),
        ((min.0 + radius, max.1 - radius), 90.0),
        ((min.0 + radius, min.1 + radius), 180.0),
    ] {
        points.extend(arc_points(center, radius, from, from + 90.0));
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Значок из одного закрашенного блока для проверки покрытия.
    fn block(min: Pt, max: Pt) -> Glyph {
        // Срез обязан быть `'static`, а границы приходят параметрами: в тесте утечка допустима.
        let parts: &'static [Part] = Box::leak(Box::new([Part::Block {
            min,
            max,
            radius: 0.0,
        }]));
        Glyph {
            name: "test",
            width: 8.0,
            height: 8.0,
            stroke: 2.0,
            parts,
        }
    }

    /// Покрытие пикселя внутри рамки значка (координаты в пикселях рамки).
    fn at(mask: &Mask, x: usize, y: usize) -> u8 {
        mask.alpha[(y + mask.pad_pixels) * mask.width + x + mask.pad_pixels]
    }

    /// Блок на целых координатах закрашивает ровно свои пиксели.
    #[test]
    fn aligned_block_covers_exactly_its_pixels() {
        let mask = block((2.0, 3.0), (4.0, 5.0)).rasterize(1.0);
        assert_eq!(at(&mask, 2, 3), 255);
        assert_eq!(at(&mask, 3, 4), 255);
        assert_eq!(at(&mask, 1, 3), 0, "левее блока пусто");
        assert_eq!(at(&mask, 4, 3), 0, "правее блока пусто");
        assert_eq!(at(&mask, 2, 5), 0, "ниже блока пусто");
    }

    /// Половина пикселя даёт примерно половину покрытия.
    #[test]
    fn half_covered_pixel_gets_half_coverage() {
        let mask = block((2.0, 2.0), (2.5, 4.0)).rasterize(1.0);
        let value = at(&mask, 2, 2) as i32;
        assert!(
            (value - 128).abs() <= 26,
            "покрытие {value}, ожидали около 128"
        );
    }

    /// Линия толщиной 2 по границе пикселей закрашивает оба соседних столбца полностью.
    #[test]
    fn two_point_line_on_a_pixel_boundary_fills_two_columns() {
        let glyph = Glyph {
            name: "test",
            width: 8.0,
            height: 8.0,
            stroke: 2.0,
            parts: &[Part::Line((4.0, 1.0), (4.0, 7.0))],
        };
        let mask = glyph.rasterize(1.0);
        assert_eq!(at(&mask, 3, 4), 255);
        assert_eq!(at(&mask, 4, 4), 255);
        assert_eq!(at(&mask, 2, 4), 0);
        assert_eq!(at(&mask, 5, 4), 0);
    }

    /// Приглушённая часть даёт пропорционально меньшее покрытие.
    #[test]
    fn faded_part_scales_coverage() {
        let glyph = Glyph {
            name: "test",
            width: 8.0,
            height: 8.0,
            stroke: 2.0,
            parts: &[Part::Faded {
                alpha: 0.5,
                part: &Part::Block {
                    min: (2.0, 2.0),
                    max: (4.0, 4.0),
                    radius: 0.0,
                },
            }],
        };
        let mask = glyph.rasterize(1.0);
        let value = at(&mask, 2, 2) as i32;
        assert!((value - 128).abs() <= 2, "покрытие {value}, ожидали 128");
    }

    /// Размер маски растёт вместе с плотностью, а запас остаётся целым числом пикселей.
    #[test]
    fn mask_size_follows_pixels_per_point() {
        let glyph = block((1.0, 1.0), (3.0, 3.0));
        for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
            let mask = glyph.rasterize(ppp);
            let pad = pad_pixels(ppp);
            assert_eq!(mask.pad_pixels, pad);
            assert_eq!(mask.width, (8.0 * ppp).ceil() as usize + 2 * pad);
            assert_eq!(mask.alpha.len(), mask.width * mask.height);
        }
    }

    /// Пустой значок даёт полностью прозрачную маску.
    #[test]
    fn empty_glyph_is_fully_transparent() {
        let glyph = Glyph {
            name: "empty",
            width: 4.0,
            height: 4.0,
            stroke: 1.0,
            parts: &[],
        };
        assert!(glyph.rasterize(1.0).alpha.iter().all(|&value| value == 0));
    }

    /// Вогнутый многоугольник закрашивается верно: внутри выемки пусто.
    #[test]
    fn concave_polygon_leaves_its_notch_empty() {
        const ARROW: &[Pt] = &[(1.0, 1.0), (7.0, 1.0), (4.0, 4.0), (7.0, 7.0), (1.0, 7.0)];
        let glyph = Glyph {
            name: "concave",
            width: 8.0,
            height: 8.0,
            stroke: 1.0,
            parts: &[Part::Fill(ARROW)],
        };
        let mask = glyph.rasterize(1.0);
        assert_eq!(at(&mask, 2, 4), 255, "тело многоугольника закрашено");
        assert_eq!(at(&mask, 6, 4), 0, "выемка справа пуста");
    }
}
