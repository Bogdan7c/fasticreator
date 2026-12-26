//! Рисунки гибкого и связей: на плитках библиотеки и списка «Physics». Это картинки, а не расчёт.
use crate::model::physics::{JointKind, LinkKind};
use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2, epaint::Mesh, vec2};
use std::f32::consts::{PI, TAU};

const LINE: f32 = 2.0;
const STEPS: u8 = 32;

/// Доли от нуля до единицы.
fn shares() -> impl Iterator<Item = f32> {
    (0..=STEPS).map(|step| f32::from(step) / f32::from(STEPS))
}

/// Верёвка или пружина в прямоугольнике. `seconds` — сколько рисунок уже движется.
pub fn link(painter: &Painter, room: Rect, kind: LinkKind, seconds: f32, ink: Color32) {
    match kind {
        LinkKind::Rope => rope(painter, room, seconds, ink),
        LinkKind::Spring => spring(painter, room, seconds, ink),
    }
}

fn rope(painter: &Painter, room: Rect, seconds: f32, ink: Color32) {
    let sway = (seconds * 4.0).sin() * room.width() * 0.05;
    let (left, right) = (room.left_top(), room.right_top());
    let sag = room.height() * 0.8;
    let course = shares().map(|share| {
        let down = 4.0 * share * (1.0 - share);
        left.lerp(right, share) + vec2(sway * down, sag * down)
    });
    painter.line(course.collect(), Stroke::new(LINE, ink));
    for nail in [left, right] {
        painter.circle_filled(nail, LINE * 1.4, ink);
    }
}

fn spring(painter: &Painter, room: Rect, seconds: f32, ink: Color32) {
    const COILS: f32 = 5.0;
    let weight = room.height() * 0.24;
    let stretch = 0.85 + 0.15 * (seconds * 7.0).cos();
    let long = (room.height() - weight) * stretch;
    let top = room.center_top();
    let half = room.height() * 0.17;
    let course = shares().map(|share| {
        let aside = (share * COILS * TAU).sin() * half;
        top + vec2(aside, share * long)
    });
    painter.line(course.collect(), Stroke::new(LINE, ink));
    let load = Rect::from_center_size(top + vec2(0.0, long + weight / 2.0), Vec2::splat(weight));
    painter.rect_filled(load, 1.0, ink);
}

/// Пластинка падает и разбивается. На стоящей плитке осколки уже немного разошлись.
pub fn shatter(painter: &Painter, room: Rect, seconds: f32, ink: Color32) {
    /// Одно падение вместе с осколками, миг удара и что видно на стоящей плитке.
    const LOOP: f32 = 1.5;
    const HIT: f32 = 0.4;
    const STILL: f32 = 0.52;
    /// Углы пластинки и точка удара в долях её стороны: осколки — треугольники вокруг неё.
    const RIM: [Vec2; 7] = [
        vec2(0.0, 0.0),
        vec2(0.6, 0.0),
        vec2(1.0, 0.0),
        vec2(1.0, 0.55),
        vec2(1.0, 1.0),
        vec2(0.0, 1.0),
        vec2(0.0, 0.4),
    ];
    const BLOW: Vec2 = vec2(0.45, 0.7);
    let side = room.height() * 0.62;
    let floor = room.bottom();
    let now = if seconds > 0.0 { seconds % LOOP } else { STILL };
    let fallen = (now.min(HIT) / HIT).powi(2);
    let top = egui::lerp(room.top()..=floor - side, fallen);
    let corner = Pos2::new(room.center().x - side / 2.0, top);
    let flown = (now - HIT).max(0.0);
    let ink = ink.gamma_multiply(1.0 - (flown / (LOOP - HIT)).powi(3));
    for (number, from) in RIM.iter().enumerate() {
        let to = RIM[(number + 1) % RIM.len()];
        let away = (*from + to) / 2.0 - BLOW;
        let drop = room.height() * 2.2 * flown * flown;
        let shift = away * room.height() * 1.7 * flown + vec2(0.0, drop);
        let place = |own: Vec2| {
            let at = corner + own * side + shift;
            Pos2::new(at.x, at.y.min(floor))
        };
        let points = vec![place(*from), place(to), place(BLOW)];
        painter.add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
    }
}

/// Планка на шарнире; у мотора вокруг него стрелка.
pub fn joint(painter: &Painter, room: Rect, kind: JointKind, seconds: f32, ink: Color32) {
    let long = room.height() * 0.8;
    let (pin, turn) = match kind {
        JointKind::Hinge => (room.center_top(), PI / 2.0 - 0.6 * (seconds * 3.5).cos()),
        JointKind::Motor => (room.center(), seconds * 3.0 - 0.5),
    };
    let way = Vec2::angled(turn);
    let thick = Stroke::new(room.height() * 0.16, ink.gamma_multiply(0.6));
    match kind {
        JointKind::Hinge => painter.line_segment([pin, pin + way * long], thick),
        JointKind::Motor => {
            painter.line_segment([pin - way * long / 2.0, pin + way * long / 2.0], thick)
        }
    };
    painter.circle_filled(pin, LINE * 1.8, ink);
    if kind == JointKind::Motor {
        turning(painter, pin, room.height() * 0.5, ink);
    }
}

/// Стрелка по кругу: крутится по часовой стрелке.
pub fn turning(painter: &Painter, middle: Pos2, radius: f32, ink: Color32) {
    let stroke = Stroke::new(LINE, ink);
    let (from, sweep) = (-PI * 0.95, PI * 0.9);
    let at = |share: f32| middle + Vec2::angled(from + sweep * share) * radius;
    painter.line(shares().map(at).collect(), stroke);
    let tip = at(1.0);
    let back = (at(0.85) - tip).normalized() * radius.min(12.0) * 0.55;
    for side in [0.7, -0.7] {
        painter.line_segment(
            [tip, tip + egui::emath::Rot2::from_angle(side) * back],
            stroke,
        );
    }
}

/// Флаг на древке.
pub fn flag(painter: &Painter, room: Rect, seconds: f32, ink: Color32) {
    let edge = |down: f32| {
        shares().map(move |share| {
            let wave = (share * 7.0 - seconds * 6.0).sin() * share * room.height() * 0.13;
            Pos2::new(
                room.left() + room.width() * share,
                room.top() + room.height() * down + wave,
            )
        })
    };
    // Волна не выпуклая, поэтому полотно собирают из полосок: одной сеткой, чтобы между ними не было швов.
    let mut sheet = Mesh::default();
    let shade = ink.gamma_multiply(0.75);
    for (high, low) in edge(0.1).zip(edge(0.72)) {
        sheet.colored_vertex(high, shade);
        sheet.colored_vertex(low, shade);
    }
    for strip in 0..u32::from(STEPS) {
        let own = strip * 2;
        sheet.add_triangle(own, own + 1, own + 2);
        sheet.add_triangle(own + 1, own + 2, own + 3);
    }
    painter.add(sheet);
    let pole = [room.left_top(), room.left_bottom()];
    painter.line_segment(pole, Stroke::new(LINE, ink));
}

/// Тело, которое сплющивается, когда касается пола. `height` — от нуля на полу до единицы вверху.
pub fn squashed(painter: &Painter, body: Rect, height: f32, ink: Color32) {
    let squash = (1.0 - height * 6.0).clamp(0.0, 1.0) * 0.35;
    let size = body.size() * vec2(1.0 + squash * 0.8, 1.0 - squash);
    let place = Rect::from_min_size(
        Pos2::new(body.center().x - size.x / 2.0, body.bottom() - size.y),
        size,
    );
    painter.rect_filled(place, size.y * 0.35, ink);
}
