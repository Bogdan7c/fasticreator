//! Подсказка внизу кадра: что делать открытым инструментом.
use crate::{config::AppConfig, theme::shape::SMALL_RADIUS};
use egui::{Align2, FontId, Painter, Rect, Vec2};

const MARGIN: f32 = 14.0;

pub(super) fn paint(painter: &Painter, stage: Rect, text: &str, config: &AppConfig) {
    let theme = &config.theme;
    let font = FontId::proportional(12.0);
    let text = painter.layout_no_wrap(text.to_owned(), font, theme.text_primary);
    let middle = stage.center_bottom() - Vec2::new(0.0, MARGIN + text.size().y);
    let place = Align2::CENTER_CENTER.anchor_size(middle, text.size());
    let plate = place.expand2(Vec2::new(10.0, 5.0));
    painter.rect_filled(plate, SMALL_RADIUS, theme.surface_raised);
    painter.galley(place.min, text, theme.text_primary);
}
