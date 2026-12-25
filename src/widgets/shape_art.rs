//! Фигура в миниатюре: на плитке библиотеки, на кнопке над кадром и на клипе таймлайна.
//!
//! Это рисунок, а не сама фигура: в кадре её чертит движок по настоящим ручкам.
use crate::model::shape::ShapeKind;
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Vec2, epaint::Vertex, pos2, vec2};
use std::f32::consts::TAU;

/// Талия звезды, доля её луча.
const WAIST: f32 = 0.45;
/// Угол между чертой стрелки и её усом.
const ARROW_ANGLE: f32 = 0.65;
const WAVE_STEPS: u8 = 24;

/// Рисует фигуру как можно крупнее внутри `room`.
pub fn paint(painter: &Painter, room: Rect, kind: ShapeKind, color: Color32) {
    let side = room.width().min(room.height());
    let center = room.center();
    match kind {
        ShapeKind::Rectangle => {
            let size = vec2((side * 1.45).min(room.width()), side * 0.86);
            let place = Rect::from_center_size(center, size);
            painter.rect_filled(place, side * 0.1, color);
        }
        ShapeKind::Ellipse => {
            painter.circle_filled(center, side / 2.0, color);
        }
        ShapeKind::Polygon => spokes(painter, center, side / 2.0, &[1.0; 5], color),
        ShapeKind::Star => {
            let ray = |index| if index % 2 == 0 { 1.0 } else { WAIST };
            let rays: [f32; 10] = std::array::from_fn(ray);
            spokes(painter, center, side * 0.55, &rays, color);
        }
        ShapeKind::Callout => {
            let size = vec2((side * 1.45).min(room.width()), side * 0.68);
            let place = Rect::from_min_size(pos2(center.x - size.x / 2.0, room.top()), size);
            painter.rect_filled(place, side * 0.1, color);
            let foot = pos2(place.left() + size.x * 0.24, place.bottom() - 0.5);
            let tail = [
                foot,
                foot + vec2(size.x * 0.24, 0.0),
                pos2(foot.x - size.x * 0.04, room.bottom()),
            ];
            painter.add(Shape::convex_polygon(
                tail.to_vec(),
                color,
                egui::Stroke::NONE,
            ));
        }
        ShapeKind::Line | ShapeKind::Arrow => {
            let half = vec2((side * 0.62).min(room.width() / 2.0), side * 0.36);
            let (from, to) = (
                center + vec2(-half.x, half.y),
                center + vec2(half.x, -half.y),
            );
            let stroke = egui::Stroke::new((side * 0.1).max(1.5), color);
            painter.line_segment([from, to], stroke);
            if kind == ShapeKind::Arrow {
                let back = (from - to).normalized() * side * 0.36;
                let turn = egui::emath::Rot2::from_angle(ARROW_ANGLE);
                painter.line_segment([to, to + turn * back], stroke);
                painter.line_segment([to, to + turn.inverse() * back], stroke);
            }
        }
        // Чужой рисунок узнают по двум горам и солнцу.
        ShapeKind::Drawing => {
            let half = vec2((side * 0.75).min(room.width() / 2.0), side * 0.42);
            let at = |x: f32, y: f32| center + vec2(x * half.x, y * half.y);
            for hill in [
                [at(-1.0, 1.0), at(-0.35, -0.6), at(0.35, 1.0)],
                [at(-0.05, 1.0), at(0.4, 0.0), at(1.0, 1.0)],
            ] {
                let hill = Shape::convex_polygon(hill.to_vec(), color, egui::Stroke::NONE);
                painter.add(hill);
            }
            painter.circle_filled(at(0.55, -0.65), side * 0.12, color);
        }
        ShapeKind::Path => {
            let half = vec2((side * 0.7).min(room.width() / 2.0), side * 0.3);
            let wave = |share: f32| {
                let x = (share * 2.0 - 1.0) * half.x;
                center + vec2(x, -(share * TAU).sin() * half.y)
            };
            let line = (0..=WAVE_STEPS).map(|step| wave(f32::from(step) / f32::from(WAVE_STEPS)));
            let width = (side * 0.1).max(1.5);
            let stroke = egui::Stroke::new(width, color);
            painter.add(Shape::line(line.collect(), stroke));
            for share in [0.0, 1.0] {
                let knot = Rect::from_center_size(wave(share), Vec2::splat(width * 2.4));
                painter.rect_filled(knot, 1.0, color);
            }
        }
    }
}

/// Лучи от середины по кругу, первый — вверх; `rays` — их длина в долях радиуса.
fn spokes(painter: &Painter, center: Pos2, radius: f32, rays: &[f32], color: Color32) {
    let count = rays.len();
    let mut mesh = Mesh::default();
    let mut corner = |place: Pos2| {
        mesh.vertices.push(Vertex {
            pos: place,
            uv: egui::epaint::WHITE_UV,
            color,
        });
    };
    corner(center);
    for (index, ray) in rays.iter().enumerate() {
        let angle = index as f32 / count as f32 * TAU;
        corner(center + Vec2::new(angle.sin(), -angle.cos()) * radius * *ray);
    }
    for index in 0..count as u32 {
        let next = (index + 1) % count as u32;
        mesh.add_triangle(0, index + 1, next + 1);
    }
    // Вокруг треугольников своей каймы нет: тонкая линия того же цвета сглаживает края.
    let edge = mesh.vertices[1..].iter().map(|vertex| vertex.pos).collect();
    painter.add(Shape::mesh(mesh));
    painter.add(Shape::closed_line(edge, egui::Stroke::new(1.0, color)));
}
