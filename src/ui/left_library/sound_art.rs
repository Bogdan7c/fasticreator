//! Плитки инструментов и звуковых обработок: силуэт того, как это звучит.
use crate::{config::AppConfig, model::sound_nodes, theme::shape::CARD_RADIUS};
use egui::{Painter, Rect, Stroke, pos2};
use property::Id;
use sound::Node;

const BARS: usize = 26;
const BAR: f32 = 1.5;
/// Поле вокруг силуэта, доля высоты плитки.
const MARGIN: f32 = 0.22;

/// Громкость звука в этой доле его длины. Силуэт выводится из описания: новому инструменту свой рисунок не нужен.
fn loudness(node: &Node, share: f32) -> f32 {
    if sound_nodes::wakes(node) == sound_nodes::Wakes::Itself {
        // Порывы: неровно, но без начала и конца.
        return 0.42 + 0.3 * (share * 17.0).sin() * (share * 7.0 + 1.0).cos();
    }
    if sound_nodes::holds_notes(node) {
        let rises = (share / knob(node, "attack", 0.05).clamp(0.03, 0.3)).min(1.0);
        let falls = ((1.0 - share) / knob(node, "release", 0.2).clamp(0.08, 0.35)).min(1.0);
        return rises.sqrt() * falls.sqrt();
    }
    let decay = knob(node, "decay", 0.5).clamp(0.12, 2.5);
    (-share * 2.8 / decay).exp()
}

/// Обычное значение ручки, как она себя называет; у инструмента без неё — `usual`.
fn knob(node: &Node, id: &str, usual: f32) -> f32 {
    let known = Id::new(id).and_then(|id| node.knob(id));
    let value = known.and_then(|knob| knob.default().number());
    value.unwrap_or(usual)
}

pub(super) fn instrument(painter: &Painter, rect: Rect, kind: Id, config: &AppConfig) {
    painter.rect_filled(rect, CARD_RADIUS, config.theme.field_bg);
    if let Some(node) = sound_nodes::instrument(kind.as_str()) {
        bars(painter, rect, config, |share| loudness(node, share));
    }
}

/// Обработка показана на одном коротком ударе: что от него останется.
pub(super) fn effect(painter: &Painter, rect: Rect, kind: Id, config: &AppConfig) {
    painter.rect_filled(rect, CARD_RADIUS, config.theme.field_bg);
    let hit = |share: f32| (-share.max(0.0) * 16.0).exp() * f32::from(share >= 0.0);
    match kind.as_str() {
        "reverb" => bars(painter, rect, config, |share| {
            hit(share).max(0.62 * (-share * 2.6).exp())
        }),
        "echo" => bars(painter, rect, config, |share| {
            let repeats = (0..4).map(|turn| {
                let turn = turn as f32;
                hit(share - turn * 0.25) * 0.62_f32.powf(turn)
            });
            repeats.fold(0.0, f32::max)
        }),
        "chorus" => bars(painter, rect, config, |share| {
            0.55 + 0.35 * (share * 19.0).sin()
        }),
        "saturate" => bars(painter, rect, config, |share| {
            ((share * 12.0).sin().abs() * 2.2).min(0.85)
        }),
        "stereo" => bars(painter, rect, config, |share| {
            0.2 + 1.4 * (share - 0.5).abs()
        }),
        _ => bars(painter, rect, config, |share| 0.8 * (1.0 - share).powf(0.7)),
    }
}

fn bars(painter: &Painter, rect: Rect, config: &AppConfig, height: impl Fn(f32) -> f32) {
    let room = rect.shrink(rect.height() * MARGIN);
    let stroke = Stroke::new(BAR, config.theme.text_primary);
    for index in 0..BARS {
        let share = index as f32 / (BARS - 1) as f32;
        let half = (height(share).clamp(0.0, 1.0) * room.height() / 2.0).max(1.0);
        let x = room.left() + share * room.width();
        let middle = room.center().y;
        painter.line_segment([pos2(x, middle - half), pos2(x, middle + half)], stroke);
    }
}
