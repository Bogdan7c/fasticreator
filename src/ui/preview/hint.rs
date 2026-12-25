//! Подсказка внизу кадра: что делать открытым инструментом.
use crate::{config::AppConfig, theme::shape::SMALL_RADIUS};
use egui::{Align2, FontId, Painter, Pos2, Rect, Vec2};

const MARGIN: f32 = 14.0;

pub(super) fn paint(painter: &Painter, stage: Rect, text: &str, config: &AppConfig) {
    paint_beside(painter, stage, text, &[], config);
}

/// То же, но подсказка не закрывает `taken`: если внизу занято, она встаёт наверху.
pub(super) fn paint_beside(
    painter: &Painter,
    stage: Rect,
    text: &str,
    taken: &[Pos2],
    config: &AppConfig,
) {
    let theme = &config.theme;
    let font = FontId::proportional(12.0);
    let text = painter.layout_no_wrap(text.to_owned(), font, theme.text_primary);
    let away = Vec2::new(0.0, MARGIN + text.size().y);
    let plate_at = |middle| {
        let place = Align2::CENTER_CENTER.anchor_size(middle, text.size());
        (place, place.expand2(Vec2::new(10.0, 5.0)))
    };
    let below = plate_at(stage.center_bottom() - away);
    let is_taken = taken.iter().any(|at| below.1.expand(MARGIN).contains(*at));
    let (place, plate) = if is_taken {
        plate_at(stage.center_top() + away)
    } else {
        below
    };
    painter.rect_filled(plate, SMALL_RADIUS, theme.surface_raised);
    painter.galley(place.min, text, theme.text_primary);
}
