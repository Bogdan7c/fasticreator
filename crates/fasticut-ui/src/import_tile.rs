//! Геометрия и painter первичного Import-действия, без input или document ownership.
//! Приложение передаёт уже разрешённые цвета состояния и английские подписи.

use crate::icons::{IconKind, draw_icon};
use egui::{Align2, Color32, FontId, Painter, Rect, Vec2};

/// Единый владелец размеров tile, в egui points. Приложение может переопределять метрики.
#[derive(Debug, Clone)]
pub struct ImportTileMetrics {
    pub expanded_height: f32,
    pub compact_height: f32,
    pub expanded_min_width: f32,
    pub icon_size: f32,
    pub corner_radius: u8,
    pub gap: f32,
    pub title_font_size: f32,
    pub hint_font_size: f32,
    pub title_offset: f32,
    pub hint_offset: f32,
}

impl Default for ImportTileMetrics {
    fn default() -> Self {
        Self {
            expanded_height: 64.0,
            compact_height: 32.0,
            expanded_min_width: 260.0,
            icon_size: 18.0,
            corner_radius: 6,
            gap: 8.0,
            title_font_size: 13.0,
            hint_font_size: 11.0,
            title_offset: 8.0,
            hint_offset: 10.0,
        }
    }
}

impl ImportTileMetrics {
    /// Widget выделяет ту же высоту, которую painter использует при выборе компактного режима.
    pub fn height_for_width(&self, width: f32) -> f32 {
        if width >= self.expanded_min_width {
            self.expanded_height
        } else {
            self.compact_height
        }
    }
}

/// Разрешённые цвета и подписи; phase/availability остаются у владельца control layer.
pub struct ImportTileAppearance<'a> {
    pub title: &'a str,
    pub hint: &'a str,
    pub fill: Color32,
    pub title_color: Color32,
    pub hint_color: Color32,
    pub icon_color: Color32,
}

/// Не создаёт hitbox; одинаковая отрисовка может использоваться любым доступным Import widget.
pub fn paint(
    painter: &Painter,
    rect: Rect,
    metrics: &ImportTileMetrics,
    appearance: ImportTileAppearance<'_>,
) {
    let painter = painter.with_clip_rect(rect);
    let expanded = rect.width() >= metrics.expanded_min_width;
    painter.rect_filled(rect, metrics.corner_radius, appearance.fill);
    let title = painter.layout_no_wrap(
        appearance.title.into(),
        FontId::proportional(metrics.title_font_size),
        appearance.title_color,
    );
    let group_width = metrics.icon_size + metrics.gap + title.size().x;
    let title_y = if expanded {
        rect.center().y - metrics.title_offset
    } else {
        rect.center().y
    };
    let icon_rect = Rect::from_center_size(
        egui::pos2(
            rect.center().x - group_width / 2.0 + metrics.icon_size / 2.0,
            title_y,
        ),
        Vec2::splat(metrics.icon_size),
    );
    draw_icon(&painter, icon_rect, IconKind::Plus, appearance.icon_color);
    painter.galley(
        egui::pos2(
            icon_rect.right() + metrics.gap,
            title_y - title.size().y / 2.0,
        ),
        title,
        appearance.title_color,
    );
    if expanded {
        painter.text(
            egui::pos2(rect.center().x, rect.center().y + metrics.hint_offset),
            Align2::CENTER_CENTER,
            appearance.hint,
            FontId::proportional(metrics.hint_font_size),
            appearance.hint_color,
        );
    }
}
