//! Частицы в миниатюре: на плитке библиотеки.
//!
//! Это рисунок, а не расчёт, но летят они по тем же ручкам, что и настоящие: новый набор сам получает свою картинку.
use crate::model::{
    mask::MaskVector,
    settings::FrameSize,
    simulation::{ParticleKnob, ParticlePreset, ParticleShape, Simulation},
    time::Time,
};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use std::f32::consts::TAU;

/// Больше частиц на плитке — каша.
const MOST: u16 = 46;
/// Во сколько раз частицы крупнее, чем в настоящем кадре такой ширины: иначе их не разглядеть.
const GROWN: f32 = 2.4;
/// Мельче и крупнее этого, в точках экрана, частица на плитке не бывает.
const RADII: [f32; 2] = [0.8, 7.0];

/// Одна частица на плитке.
struct Mote {
    at: Pos2,
    way: Vec2,
    radius: f32,
    turn: f32,
    color: Color32,
}

/// Рисует полёт частиц набора в прямоугольнике `room`.
pub fn paint(painter: &Painter, room: Rect, preset: &ParticlePreset, plain: Color32) {
    let Ok(frame) = FrameSize::new(1920, 1080) else {
        return;
    };
    let own = preset.simulation(frame);
    let shape = own.shape_at(Time::ZERO);
    let count = |knob| own.number_at(knob, Time::ZERO);
    let alive = count(ParticleKnob::Rate) * count(ParticleKnob::Life) + count(ParticleKnob::Burst);
    let shown = (alive as u16).clamp(8, MOST);
    for number in 0..shown {
        paint_mote(painter, &mote(&own, number, frame, room), shape, plain);
    }
}

/// Знак частиц на клипе таймлайна: несколько точек разного размера.
pub fn mark(painter: &Painter, room: Rect, color: Color32) {
    let dots = [
        (0.2, 0.25, 0.1),
        (0.7, 0.15, 0.14),
        (0.45, 0.6, 0.17),
        (0.85, 0.75, 0.1),
        (0.1, 0.85, 0.12),
    ];
    for (x, y, radius) in dots {
        let at = room.min + vec2(room.width() * x, room.height() * y);
        painter.circle_filled(at, room.height() * radius, color);
    }
}

/// Где частица `number` на плитке. Случайность у неё своя, но всегда одна и та же.
fn mote(own: &Simulation, number: u16, frame: FrameSize, room: Rect) -> Mote {
    let value = |knob| own.number_at(knob, Time::ZERO);
    let chance = |lane: u16| {
        let mixed = (f32::from(number) * 12.9898 + f32::from(lane) * 78.233).sin() * 43_758.547;
        mixed.fract().abs()
    };
    let around = |lane: u16| chance(lane) * 2.0 - 1.0;
    let (place, sides) = (
        own.vector_at(ParticleKnob::Place, Time::ZERO),
        own.vector_at(ParticleKnob::Sides, Time::ZERO),
    );
    let angle = value(ParticleKnob::Course) + around(1) * value(ParticleKnob::Spread) / 2.0;
    let random = 1.0 + around(2) * value(ParticleKnob::SpeedRandom) / 100.0;
    let speed = value(ParticleKnob::OwnSpeed) * random;
    // Залп виден, пока он ещё в воздухе.
    let is_shot = value(ParticleKnob::Rate) == 0.0;
    let life = value(ParticleKnob::Life);
    let age = if is_shot {
        0.5 + chance(3) * 0.8
    } else {
        chance(3) * life
    };
    let (sin, cos) = angle.to_radians().sin_cos();
    let drag = value(ParticleKnob::Drag) / 100.0;
    // Воздух тормозит: путь растёт всё медленнее.
    let slowed = if drag > 0.0 {
        (1.0 - (-drag * age).exp()) / drag
    } else {
        age
    };
    let gravity = value(ParticleKnob::Gravity);
    let fall = gravity * slowed * age / 2.0;
    let (wind_sin, wind_cos) = value(ParticleKnob::WindTurn).to_radians().sin_cos();
    let carried = value(ParticleKnob::Wind) * (age - slowed);
    let flown = MaskVector::new(
        place.x + around(4) * sides.x / 2.0 + cos * speed * slowed + wind_cos * carried,
        place.y + around(5) * sides.y / 2.0 + sin * speed * slowed + fall + wind_sin * carried,
    );
    let [width, height] = [frame.width() as f32, frame.height() as f32];
    let at = pos2(
        room.center().x + flown.x / width * room.width(),
        room.center().y + flown.y / height * room.height(),
    );
    let kept = (-drag * age).exp();
    let way = vec2(
        cos * speed * kept + wind_cos * value(ParticleKnob::Wind) * (1.0 - kept),
        sin * speed * kept + gravity * slowed,
    );
    let size = value(ParticleKnob::OwnSize)
        * (1.0 + around(6) * value(ParticleKnob::SizeRandom) / 100.0)
        * (1.0 + (value(ParticleKnob::SizeEnd) / 100.0 - 1.0) * age / life.max(0.1));
    let share = if own.is_mixed_at(Time::ZERO) {
        chance(7)
    } else {
        age / life.max(0.1)
    };
    let paint = own
        .colors_at(Time::ZERO)
        .map(|colors| colors.color_at(share));
    let [red, green, blue, alpha] =
        paint.map_or([255; 4], |color| color.map(|part| (part * 255.0) as u8));
    Mote {
        at,
        way: way * room.width() / width,
        radius: (size / width * room.width() * GROWN / 2.0).clamp(RADII[0], RADII[1]),
        turn: chance(8) * TAU,
        color: Color32::from_rgba_unmultiplied(red, green, blue, alpha),
    }
}

fn paint_mote(painter: &Painter, mote: &Mote, shape: ParticleShape, plain: Color32) {
    let Mote {
        at,
        way,
        radius,
        turn,
        color,
    } = *mote;
    match shape {
        ParticleShape::Soft | ParticleShape::Flake => {
            painter.circle_filled(at, radius * 1.4, color.gamma_multiply(0.3));
            painter.circle_filled(at, radius, color);
        }
        ParticleShape::Disc | ParticleShape::Spark => {
            // Быстрые частицы видны чертой.
            let trail = way * 0.04;
            let width = Stroke::new((radius * 1.4).min(2.0), color);
            painter.line_segment([at - trail, at + trail], width);
            if trail.length() < radius {
                painter.circle_filled(at, radius, color);
            }
        }
        ParticleShape::Ring => {
            painter.circle_stroke(at, radius, Stroke::new(1.0, color));
        }
        ParticleShape::Square => {
            let corner = |step: f32| {
                let angle = turn + step * TAU / 4.0;
                at + vec2(angle.cos() * 1.5, angle.sin()) * radius
            };
            let corners = [0.0, 1.0, 2.0, 3.0].map(corner).to_vec();
            painter.add(Shape::convex_polygon(corners, color, Stroke::NONE));
        }
        ParticleShape::Picture => {
            // Какой будет картинка, ещё не знает никто: рамки с крестиком.
            let frame = Rect::from_center_size(at, Vec2::splat(radius * 2.0));
            let line = Stroke::new(1.0, plain);
            painter.rect_stroke(frame, 1.5, line, egui::StrokeKind::Middle);
            for way in [vec2(radius * 0.45, 0.0), vec2(0.0, radius * 0.45)] {
                painter.line_segment([at - way, at + way], line);
            }
        }
    }
}
