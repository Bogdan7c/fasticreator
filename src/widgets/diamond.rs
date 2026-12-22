//! Ромб ключевого кадра. Рисуется линиями: в шрифте интерфейса пустого ромба нет.

use egui::{Color32, Painter, Pos2, Shape, Stroke};

/// Половина диагонали ромба.
const HALF_SIZE: f32 = 5.0;

/// Закрашенный ромб — ключи есть, контур — анимации у параметра нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiamondFill {
    Solid,
    Outline,
}

pub fn paint_diamond(painter: &Painter, center: Pos2, color: Color32, fill: DiamondFill) {
    let points = vec![
        Pos2::new(center.x, center.y - HALF_SIZE),
        Pos2::new(center.x + HALF_SIZE, center.y),
        Pos2::new(center.x, center.y + HALF_SIZE),
        Pos2::new(center.x - HALF_SIZE, center.y),
    ];
    let inside = match fill {
        DiamondFill::Solid => color,
        DiamondFill::Outline => Color32::TRANSPARENT,
    };
    let stroke = Stroke::new(1.2, color);
    painter.add(Shape::convex_polygon(points, inside, stroke));
}
