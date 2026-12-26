//! Пассивная подсказка пустой области. Не создаёт hitbox и не перехватывает drop/seek.

use crate::icons::{IconKind, draw_icon};
use egui::{Color32, FontId, Painter, Rect, Vec2};

/// Все параметры оформления явные: primitive не знает тему или модель приложения.
pub struct EmptyHint<'a> {
    pub label: &'a str,
    pub color: Color32,
    pub font: FontId,
    pub icon_size: f32,
    pub gap: f32,
}

/// Центрируем группу по готовой области владельца layout; длинный текст переносится.
pub fn paint(painter: &Painter, area: Rect, hint: EmptyHint<'_>) {
    if !area.is_positive() {
        return;
    }
    let painter = painter.with_clip_rect(area);
    let text_width = (area.width() - hint.icon_size - hint.gap).max(1.0);
    let label = painter.layout(hint.label.into(), hint.font, hint.color, text_width);
    let width = hint.icon_size + hint.gap + label.size().x;
    let left = area.center().x - width / 2.0;
    let icon = Rect::from_center_size(
        egui::pos2(left + hint.icon_size / 2.0, area.center().y),
        Vec2::splat(hint.icon_size),
    );
    draw_icon(&painter, icon, IconKind::Media, hint.color);
    painter.galley(
        egui::pos2(
            icon.right() + hint.gap,
            area.center().y - label.size().y / 2.0,
        ),
        label,
        hint.color,
    );
}
