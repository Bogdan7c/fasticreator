//! Контуры букв отрезками. Видеокарта считает по ним расстояние до края, и буква остаётся
//! чёткой в любом размере.
use crate::typeset::Face;
use i_overlay::{core::fill_rule::FillRule, float::simplify::SimplifyShape};
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    instance::{LocationRef, NormalizedCoord, Size},
    outline::{DrawSettings, OutlinePen},
};
use std::{collections::HashMap, sync::Arc};

/// Отрезок границы: `[x0, y0, x1, y1]`.
pub type Segment = [f32; 4];

/// Буква в долях кегля: ноль — начало на опорной линии, ось Y направлена вниз.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contour {
    /// Граница без самопересечений: по одну сторону каждого отрезка буква, по другую — фон.
    pub segments: Vec<Segment>,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Contour {
    /// Рисовать нечего: пробел или знак без контура.
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }
}

/// На сколько пикселей ломаная может отойти от настоящей кривой.
const FLATNESS: f32 = 0.08;
/// Больше отрезков на одну кривую не нужно даже букве во весь кадр 8K.
const MAX_CURVE_STEPS: f32 = 64.0;
/// Сколько контуров помнить. При превышении запас начинается заново.
const CACHE_LIMIT: usize = 4096;

/// Запас готовых контуров.
#[derive(Default)]
pub struct Outlines {
    known: HashMap<(Face, u32, u32), Arc<Contour>>,
}

impl Outlines {
    /// Контур знака. `pixels_per_em` — размер, в котором его покажут: крупной букве нужно
    /// больше отрезков.
    pub fn contour(&mut self, face: &Face, glyph: u32, pixels_per_em: f32) -> Arc<Contour> {
        // Шаг вдвое: при плавном увеличении контур не строится заново каждый кадр.
        let detail = (pixels_per_em.clamp(16.0, 16384.0) as u32).next_power_of_two();
        let key = (face.clone(), glyph, detail);
        if let Some(contour) = self.known.get(&key) {
            return contour.clone();
        }
        let contour = Arc::new(trace(face, glyph, FLATNESS / detail as f32));
        if self.known.len() >= CACHE_LIMIT {
            self.known.clear();
        }
        self.known.insert(key, contour.clone());
        contour
    }
}

fn trace(face: &Face, glyph: u32, tolerance: f32) -> Contour {
    let Some(rings) = read_rings(face, glyph, tolerance) else {
        return Contour::default();
    };
    // Внутренние края наложенных штрихов дали бы внутри буквы светлые линии.
    let shapes = rings.simplify_shape(FillRule::NonZero);
    let mut contour = Contour {
        segments: Vec::new(),
        left: f32::MAX,
        top: f32::MAX,
        right: f32::MIN,
        bottom: f32::MIN,
    };
    for ring in shapes.iter().flatten() {
        for (index, from) in ring.iter().enumerate() {
            let to = ring[(index + 1) % ring.len()];
            contour.segments.push([from[0], from[1], to[0], to[1]]);
            contour.left = contour.left.min(from[0]);
            contour.top = contour.top.min(from[1]);
            contour.right = contour.right.max(from[0]);
            contour.bottom = contour.bottom.max(from[1]);
        }
    }
    if contour.is_empty() {
        return Contour::default();
    }
    contour
}

/// Замкнутые ломаные знака; `None` — у шрифта нет для него контура.
fn read_rings(face: &Face, glyph: u32, tolerance: f32) -> Option<Vec<Vec<[f32; 2]>>> {
    let font = FontRef::from_index(face.font.data.as_ref(), face.font.index).ok()?;
    let units = font
        .metrics(Size::unscaled(), LocationRef::default())
        .units_per_em;
    let coords: Vec<_> = face
        .coords
        .iter()
        .map(|coord| NormalizedCoord::from_bits(*coord))
        .collect();
    let mut pen = Tracer {
        scale: 1.0 / f32::from(units.max(1)),
        slant: face.slant(),
        tolerance,
        rings: Vec::new(),
        ring: Vec::new(),
        last: [0.0; 2],
    };
    let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::new(&coords));
    font.outline_glyphs()
        .get(GlyphId::new(glyph))?
        .draw(settings, &mut pen)
        .ok()?;
    pen.finish_ring();
    Some(pen.rings)
}

/// Переводит кривые шрифта в ломаные.
struct Tracer {
    scale: f32,
    slant: f32,
    tolerance: f32,
    rings: Vec<Vec<[f32; 2]>>,
    ring: Vec<[f32; 2]>,
    last: [f32; 2],
}

impl Tracer {
    fn place(&self, x: f32, y: f32) -> [f32; 2] {
        [(x + y * self.slant) * self.scale, -y * self.scale]
    }

    fn finish_ring(&mut self) {
        let ring = std::mem::take(&mut self.ring);
        if ring.len() >= 3 {
            self.rings.push(ring);
        }
    }

    /// Делит кривую на отрезки. `bend` — насколько она отходит от прямой.
    fn curve(&mut self, bend: f32, end: [f32; 2], point: impl Fn(f32) -> [f32; 2]) {
        let steps = (bend / self.tolerance).sqrt().ceil();
        let steps = steps.clamp(1.0, MAX_CURVE_STEPS) as usize;
        for step in 1..steps {
            self.ring.push(point(step as f32 / steps as f32));
        }
        self.ring.push(end);
        self.last = end;
    }
}

/// Длина второй разности трёх соседних точек: ноль — они на одной прямой.
fn second_difference(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1])
}

fn mix(a: [f32; 2], b: [f32; 2], share: f32) -> [f32; 2] {
    [0, 1].map(|axis| a[axis] + (b[axis] - a[axis]) * share)
}

impl OutlinePen for Tracer {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish_ring();
        self.last = self.place(x, y);
        self.ring.push(self.last);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.last = self.place(x, y);
        self.ring.push(self.last);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (from, control, to) = (self.last, self.place(cx, cy), self.place(x, y));
        let bend = second_difference(from, control, to) / 4.0;
        self.curve(bend, to, |share| {
            mix(mix(from, control, share), mix(control, to, share), share)
        });
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (from, a, b, to) = (
            self.last,
            self.place(ax, ay),
            self.place(bx, by),
            self.place(x, y),
        );
        let bend = second_difference(from, a, b).max(second_difference(a, b, to)) * 0.75;
        self.curve(bend, to, |share| {
            let middle = mix(a, b, share);
            let start = mix(mix(from, a, share), middle, share);
            let finish = mix(middle, mix(b, to, share), share);
            mix(start, finish, share)
        });
    }

    fn close(&mut self) {
        self.finish_ring();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Alignment, Fonts, LetterStyle, Room, TextBlock, fonts::DEFAULT_FAMILY};

    fn contour_of(letter: &str, weight: u16, pixels: f32) -> Arc<Contour> {
        let set = Fonts::new().typeset(&TextBlock {
            text: letter.to_owned(),
            style: LetterStyle {
                family: DEFAULT_FAMILY.to_owned(),
                weight,
                italic: false,
                size: 100.0,
                spacing: 0.0,
            },
            parts: Vec::new(),
            alignment: Alignment::Left,
            line_spacing: 1.0,
            room: Room::Wrap(1000.0),
            digits: crate::Digits::AsDrawn,
        });
        let glyph = set.glyphs[0];
        Outlines::default().contour(&set.faces[glyph.face], glyph.glyph, pixels)
    }

    /// Площадь со знаком: дырки вычитаются.
    fn area(contour: &Contour) -> f32 {
        let twice: f32 = contour
            .segments
            .iter()
            .map(|[x0, y0, x1, y1]| x0 * y1 - x1 * y0)
            .sum();
        (twice / 2.0).abs()
    }

    #[test]
    fn a_letter_stands_on_the_baseline_and_has_a_hole() {
        let o = contour_of("O", 400, 100.0);
        assert!(o.top < -0.6 && o.top > -0.9, "{o:?}");
        assert!(o.bottom.abs() < 0.05);
        let filled = (o.right - o.left) * (o.bottom - o.top);
        assert!(area(&o) < filled * 0.5, "середина буквы пустая");
    }

    #[test]
    fn a_heavier_weight_covers_more() {
        assert!(area(&contour_of("H", 900, 100.0)) > area(&contour_of("H", 300, 100.0)) * 1.8);
    }

    #[test]
    fn a_big_letter_gets_more_segments_but_keeps_its_shape() {
        let small = contour_of("S", 400, 20.0);
        let big = contour_of("S", 400, 2000.0);
        assert!(big.segments.len() > small.segments.len() * 3);
        assert!((area(&big) - area(&small)).abs() < area(&big) * 0.01);
    }

    #[test]
    fn overlapping_strokes_leave_no_edges_inside() {
        // Штрихи «t» в переменном шрифте — отдельные перекрытые фигуры: граница одна.
        let t = contour_of("t", 700, 100.0);
        let mut starts = 0;
        for (index, segment) in t.segments.iter().enumerate() {
            let previous = t.segments[(index + t.segments.len() - 1) % t.segments.len()];
            starts += usize::from(previous[2..] != segment[..2]);
        }
        assert!(starts <= 1, "контуров внутри буквы: {starts}");
    }
}
