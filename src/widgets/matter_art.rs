//! Рисунки вещества на плитках библиотеки: вода, песок, снег, мёд, желе, глина, дым и огонь. Это картинки, а не расчёт.
use crate::model::physics::MatterKind;
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, epaint::Mesh, vec2};
use std::f32::consts::TAU;

const STEPS: u8 = 40;
/// Насколько бледнее самого рисунка то, что лежит в тени.
const SHADE: f32 = 0.55;

pub fn paint(painter: &Painter, rect: Rect, kind: MatterKind, ink: Color32) {
    let room = rect.shrink(rect.height() * 0.16);
    match kind {
        MatterKind::Water => water(painter, room, ink),
        MatterKind::Honey => honey(painter, room, ink),
        MatterKind::Jelly => jelly(painter, room, ink),
        MatterKind::Clay => clay(painter, room, ink),
        MatterKind::Sand => heap(painter, room, ink, |share| {
            (1.0 - (share * 2.0 - 1.0).abs()) * 0.7
        }),
        MatterKind::Snow => heap(painter, room, ink, |share| {
            let round = (1.0 - (share * 2.0 - 1.0).powi(2)).max(0.0).sqrt();
            round * 0.5 + (share * TAU * 2.0).sin().abs() * 0.12 * round
        }),
        MatterKind::Smoke => smoke(painter, room, ink),
        MatterKind::Fire => fire(painter, room, ink),
    }
}

/// Клубы, которые к верху растут и бледнеют.
fn smoke(painter: &Painter, room: Rect, ink: Color32) {
    /// Середина и радиус клуба в долях высоты рисунка, начиная с самого бледного.
    const PUFFS: [[f32; 3]; 5] = [
        [0.62, 0.16, 0.17],
        [0.4, 0.26, 0.21],
        [0.58, 0.45, 0.19],
        [0.45, 0.66, 0.15],
        [0.5, 0.87, 0.11],
    ];
    // Клубы непрозрачны: иначе один просвечивал бы сквозь другой.
    let ground = painter.ctx().global_style().visuals.extreme_bg_color;
    for (number, [x, y, radius]) in PUFFS.into_iter().enumerate() {
        let near = (number + 1) as f32 / PUFFS.len() as f32;
        let middle = at(room, 0.5, y) + vec2((x - 0.5) * room.height(), 0.0);
        let ink = ground.lerp_to_gamma(ink, SHADE * 0.5 + near * (1.0 - SHADE * 0.5));
        painter.circle_filled(middle, radius * room.height(), ink);
    }
}

/// Язык пламени и ещё один внутри него.
fn fire(painter: &Painter, room: Rect, ink: Color32) {
    let tongue = |size: f32, ink: Color32| {
        let bottom = at(room, 0.5, 1.0);
        let side = |share: f32, way: f32| {
            // Внизу круглый, к верху сужается и чуть закручен.
            let wide = (share * std::f32::consts::PI).sin().powf(0.75) * (1.0 - share * 0.55);
            let sways = (share * 2.6).sin() * share * 0.08;
            let out = vec2(way * wide * 0.36 + sways, -share);
            bottom + out * room.height() * size
        };
        let mut mesh = Mesh::default();
        for step in 0..=u32::from(STEPS) {
            let share = step as f32 / f32::from(STEPS);
            mesh.colored_vertex(side(share, -1.0), ink);
            mesh.colored_vertex(side(share, 1.0), ink);
            if step > 0 {
                let last = step * 2;
                mesh.add_triangle(last - 2, last - 1, last);
                mesh.add_triangle(last - 1, last, last + 1);
            }
        }
        painter.add(Shape::mesh(mesh));
    };
    tongue(1.0, ink.gamma_multiply(SHADE));
    tongue(0.55, ink);
}

/// Точка рисунка: доли от левого верхнего угла.
fn at(room: Rect, x: f32, y: f32) -> Pos2 {
    room.left_top() + vec2(room.width() * x, room.height() * y)
}

/// Заливает всё от кривой до дна. `height` — высота в долях рисунка по доле ширины.
fn filled(painter: &Painter, room: Rect, ink: Color32, height: impl Fn(f32) -> f32) {
    let mut mesh = Mesh::default();
    for step in 0..=u32::from(STEPS) {
        let share = step as f32 / f32::from(STEPS);
        mesh.colored_vertex(at(room, share, 1.0 - height(share)), ink);
        mesh.colored_vertex(at(room, share, 1.0), ink);
        if step > 0 {
            let last = step * 2;
            mesh.add_triangle(last - 2, last - 1, last);
            mesh.add_triangle(last - 1, last, last + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
}

fn water(painter: &Painter, room: Rect, ink: Color32) {
    let wave = |start: f32| move |share: f32| 0.42 + 0.07 * (share * TAU * 1.5 + start).sin();
    filled(painter, room, ink.gamma_multiply(SHADE), wave(2.2));
    filled(painter, room, ink, |share| wave(0.0)(share) - 0.1);
    drop(painter, at(room, 0.5, 0.18), room.height() * 0.13, ink);
}

/// Капля остриём вверх.
fn drop(painter: &Painter, middle: Pos2, radius: f32, ink: Color32) {
    painter.circle_filled(middle, radius, ink);
    let side = radius * 0.86;
    let tip = vec2(0.0, -radius * 1.9);
    let points = vec![
        middle + vec2(-side, -radius * 0.5),
        middle + tip,
        middle + vec2(side, -radius * 0.5),
    ];
    painter.add(Shape::convex_polygon(points, ink, Stroke::NONE));
}

/// Струя тянется сверху и растекается внизу лужей.
fn honey(painter: &Painter, room: Rect, ink: Color32) {
    let jet = Rect::from_min_max(at(room, 0.45, 0.0), at(room, 0.55, 0.9));
    painter.rect_filled(jet, 0.0, ink);
    filled(painter, room, ink, |share| {
        let near = (share * 2.0 - 1.0).abs();
        (1.0 - near * near).max(0.0) * 0.22 + (1.0 - near * 5.0).max(0.0) * 0.18
    });
}

fn jelly(painter: &Painter, room: Rect, ink: Color32) {
    let side = room.height() * 0.8;
    let block = Rect::from_center_size(at(room, 0.5, 0.6), vec2(side, side));
    painter.rect_filled(block, side * 0.24, ink.gamma_multiply(SHADE));
    let glint = Rect::from_min_size(
        block.min + Vec2::splat(side * 0.16),
        vec2(side * 0.34, side * 0.1),
    );
    painter.rect_filled(glint, side * 0.05, ink);
    // Дрожит: по дуге с каждой стороны.
    for way in [-1.0, 1.0] {
        let points = (0..=STEPS).map(|step| {
            let share = f32::from(step) / f32::from(STEPS) * 2.0 - 1.0;
            let bulge = side * (0.66 + 0.08 * (1.0 - share * share));
            block.center() + vec2(way * bulge, share * side * 0.3)
        });
        painter.line(points.collect(), Stroke::new(2.0, ink));
    }
}

/// Брусок, на котором остался отпечаток.
fn clay(painter: &Painter, room: Rect, ink: Color32) {
    let block = Rect::from_min_max(at(room, 0.18, 0.0), at(room, 0.82, 1.0));
    filled(painter, block, ink, |share| {
        let near = (share * 2.0 - 1.0).abs();
        0.62 - 0.3 * (1.0 - near * near * 2.4).max(0.0)
    });
}

/// Куча с крупинками, которые ещё падают.
fn heap(painter: &Painter, room: Rect, ink: Color32, height: impl Fn(f32) -> f32) {
    /// Места летящих крупинок: доли рисунка.
    const FLYING: [[f32; 2]; 5] = [
        [0.5, 0.02],
        [0.44, 0.13],
        [0.56, 0.18],
        [0.47, 0.3],
        [0.36, 0.24],
    ];
    filled(painter, room, ink, height);
    let grain = (room.height() * 0.035).max(1.0);
    for [x, y] in FLYING {
        painter.circle_filled(at(room, x, y), grain, ink);
    }
}
