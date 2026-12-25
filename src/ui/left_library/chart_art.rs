//! Рисунки плиток с диаграммами: одни и те же четыре числа, нарисованные по-разному.
use crate::{config::AppConfig, model::chart::ChartKind};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use std::f32::consts::{FRAC_PI_2, TAU};

const VALUES: [f32; 4] = [1.0, 0.72, 0.5, 0.3];
/// Просвет между полосами, доля шага.
const GAP: f32 = 0.35;
const LINE: f32 = 2.0;
/// Из стольких отрезков сложена полная окружность кольца.
const STEPS: f32 = 48.0;

/// Первая деталь выделена, как и у новой диаграммы.
fn ink(index: usize, config: &AppConfig) -> Color32 {
    if index == 0 {
        config.theme.accent
    } else {
        config.theme.text_secondary
    }
}

pub(super) fn paint(painter: &Painter, room: Rect, kind: ChartKind, config: &AppConfig) {
    match kind {
        ChartKind::Bars | ChartKind::Columns => bars(painter, room, kind, config),
        ChartKind::Line => line(painter, room, config),
        ChartKind::Donut => donut(painter, room, config),
    }
}

fn bars(painter: &Painter, room: Rect, kind: ChartKind, config: &AppConfig) {
    let count = VALUES.len() as f32;
    for (index, value) in VALUES.into_iter().enumerate() {
        let from = index as f32 / count;
        let to = from + (1.0 - GAP) / count;
        let (from, to) = match kind {
            ChartKind::Columns => (vec2(from, 1.0 - value), vec2(to, 1.0)),
            _ => (vec2(0.0, from), vec2(value, to)),
        };
        let bar = Rect::from_min_max(room.lerp_inside(from), room.lerp_inside(to));
        painter.rect_filled(bar, 1.0, ink(index, config));
    }
}

fn line(painter: &Painter, room: Rect, config: &AppConfig) {
    let heights = VALUES.into_iter().rev().enumerate();
    let step = 1.0 / (VALUES.len() - 1) as f32;
    let points: Vec<Pos2> = heights
        .map(|(index, value)| room.lerp_inside(vec2(index as f32 * step, 1.0 - value)))
        .collect();
    for point in &points {
        painter.circle_filled(*point, LINE, config.theme.accent);
    }
    let stroke = Stroke::new(LINE, config.theme.accent);
    painter.add(Shape::line(points, stroke));
}

fn donut(painter: &Painter, room: Rect, config: &AppConfig) {
    let whole: f32 = VALUES.iter().sum();
    let thick = room.height() * 0.24;
    let radius = (room.height() - thick) / 2.0;
    let mut turned = 0.0;
    for (index, value) in VALUES.into_iter().enumerate() {
        let sweep = value / whole;
        // Щель между кусками: иначе серые слились бы в один.
        let shown = sweep - 0.02;
        let steps = (shown * STEPS).ceil().max(1.0);
        let points = (0..=steps as usize).map(|step| {
            let share = turned + shown * step as f32 / steps;
            let (sin, cos) = (share * TAU - FRAC_PI_2).sin_cos();
            room.center() + pos2(cos, sin).to_vec2() * radius
        });
        let stroke = Stroke::new(thick, ink(index, config));
        painter.add(Shape::line(points.collect(), stroke));
        turned += sweep;
    }
}
