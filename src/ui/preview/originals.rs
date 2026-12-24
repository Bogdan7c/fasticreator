//! Подпись на кадре, пока отрезок проверяют по исходникам.
use crate::{
    config::AppConfig,
    state::originals::{OriginalsCheck, OriginalsWork},
    theme::shape::SMALL_RADIUS,
};
use egui::{Align2, FontId, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType};

const INSET: f32 = 10.0;
const HEIGHT: f32 = 24.0;
const PADDING: f32 = 9.0;
const DOT: f32 = 3.5;
const TEXT_SIZE: f32 = 12.0;

/// Внизу кадра: верх занимают подписи сравнения.
pub(super) fn badge(ui: &mut Ui, seen: Rect, check: &OriginalsCheck, config: &AppConfig) {
    let theme = &config.theme;
    let (text, hint) = match check.work {
        OriginalsWork::Rendering(done) => (
            format!("Original · rendering {:.0}%", done * 100.0),
            "This frame is already exact. Smooth playback is on its way.",
        ),
        OriginalsWork::Ready => (
            "Original · ready".to_owned(),
            "Rendered from the original files at full size, as export will do it.",
        ),
        OriginalsWork::Failed => (
            "Original · live".to_owned(),
            "This part could not be rendered ahead. It is exact, but may not play smoothly.",
        ),
    };
    let font = FontId::proportional(TEXT_SIZE);
    let ink = theme.overlay_text;
    let galley = ui.painter().layout_no_wrap(text.clone(), font.clone(), ink);
    let mark = 2.0 * DOT + PADDING * 0.7;
    let size = Vec2::new(galley.size().x + 2.0 * PADDING + mark, HEIGHT);
    let corner = seen.left_bottom() + Vec2::new(INSET, -INSET - HEIGHT);
    let rect = Rect::from_min_size(corner, size);
    let response = ui.interact(rect, ui.id().with("originals-badge"), Sense::hover());
    ui.painter()
        .rect_filled(rect, SMALL_RADIUS, theme.overlay_bg);
    let dot = rect.left_center() + Vec2::new(PADDING + DOT, 0.0);
    ui.painter().circle_filled(dot, DOT, theme.accent);
    let start = rect.left_center() + Vec2::new(PADDING + mark, 0.0);
    ui.painter()
        .text(start, Align2::LEFT_CENTER, &text, font, ink);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &text));
    response.on_hover_text(hint);
}
