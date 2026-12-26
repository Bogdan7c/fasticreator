//! Рисунки плиток разделов Matter, Forces и Connect.
use crate::{
    config::AppConfig,
    library::WorldPiece,
    model::physics::ForceKind,
    theme::shape::CARD_RADIUS,
    widgets::{matter_art, physics_art},
};
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke, Vec2, emath::Rot2, vec2};
use std::f32::consts::TAU;

const LINE: f32 = 2.0;
const HEAD: f32 = 5.0;
/// Земля лежит на дне плитки и повторяет её скруглённые углы.
const LOW_CORNERS: CornerRadius = CornerRadius {
    nw: 0,
    ne: 0,
    sw: CARD_RADIUS as u8,
    se: CARD_RADIUS as u8,
};
/// Стрелок у силы, которая толкает от себя или тянет к себе.
const RAYS: u8 = 6;

pub(super) fn paint(painter: &Painter, rect: Rect, piece: WorldPiece, config: &AppConfig) {
    let ink = config.theme.text_primary;
    let room = rect.shrink(rect.height() * 0.2);
    let middle = room.center();
    match piece {
        WorldPiece::Matter(matter) => matter_art::paint(painter, rect, matter, ink),
        WorldPiece::Force(ForceKind::Gravity) => {
            arrow(painter, room.center_top(), room.center_bottom(), ink);
        }
        WorldPiece::Force(ForceKind::Wind) => {
            let half = room.height() / 2.0;
            for (row, length) in [(-0.7, 0.8), (0.0, 1.2), (0.7, 0.9)] {
                let left = middle + vec2(-half * 1.2, half * row);
                arrow(painter, left, left + vec2(half * 2.0 * length, 0.0), ink);
            }
        }
        WorldPiece::Force(ForceKind::Vortex) => vortex(painter, middle, room.height() / 2.0, ink),
        WorldPiece::Force(ForceKind::Push) => {
            rays(painter, middle, room.height() / 2.0, ink, Way::Out)
        }
        WorldPiece::Force(ForceKind::Pull) => {
            rays(painter, middle, room.height() / 2.0, ink, Way::In)
        }
        WorldPiece::Link(link) => {
            let own = room.shrink2(vec2(room.width() * 0.18, 0.0));
            physics_art::link(painter, own, link, 0.0, ink);
        }
        WorldPiece::Joint(joint) => physics_art::joint(painter, room, joint, 0.0, ink),
        WorldPiece::Ground => {
            let ground = Rect::from_min_max(
                rect.left_bottom() - vec2(0.0, rect.height() * 0.22),
                rect.right_bottom(),
            );
            painter.rect_filled(ground, LOW_CORNERS, ink.gamma_multiply(0.6));
            painter.circle_filled(ground.center_top() - vec2(0.0, 7.0), 7.0, ink);
        }
        WorldPiece::Wall => {
            let wall = Rect::from_center_size(
                middle + vec2(room.width() * 0.2, 0.0),
                vec2(rect.height() * 0.16, room.height()),
            );
            painter.rect_filled(wall, 0.0, ink.gamma_multiply(0.6));
            painter.circle_filled(wall.left_center() - vec2(7.0, 0.0), 7.0, ink);
        }
    }
}

fn arrow(painter: &Painter, from: Pos2, to: Pos2, ink: Color32) {
    let stroke = Stroke::new(LINE, ink);
    painter.line_segment([from, to], stroke);
    let back = (from - to).normalized() * HEAD;
    for side in [0.6, -0.6] {
        painter.line_segment([to, to + Rot2::from_angle(side) * back], stroke);
    }
}

fn vortex(painter: &Painter, middle: Pos2, radius: f32, ink: Color32) {
    const STEPS: u8 = 48;
    const TURNS: f32 = 1.75;
    let points: Vec<Pos2> = (0..=STEPS)
        .map(|step| {
            let share = f32::from(step) / f32::from(STEPS);
            middle + Vec2::angled(share * TURNS * TAU) * radius * share
        })
        .collect();
    let stroke = Stroke::new(LINE, ink);
    if let [.., before, tip] = points[..] {
        arrow(painter, before, tip, ink);
    }
    painter.line(points, stroke);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Out,
    In,
}

fn rays(painter: &Painter, middle: Pos2, radius: f32, ink: Color32, way: Way) {
    painter.circle_filled(middle, 2.5, ink);
    for number in 0..RAYS {
        let side = Vec2::angled(f32::from(number) / f32::from(RAYS) * TAU);
        let (near, far) = (middle + side * radius * 0.4, middle + side * radius * 1.05);
        match way {
            Way::Out => arrow(painter, near, far, ink),
            Way::In => arrow(painter, far, near, ink),
        }
    }
}
