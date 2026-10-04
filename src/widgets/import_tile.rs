//! Input/focus адаптер Import tile; общие метрики и painter живут в fasticut-ui.

use crate::config::AppConfig;
use crate::widgets::chrome::draw_focus_ring;
use crate::widgets::control::{
    Availability, ControlState, ControlStyle, Selection, accessible_label, allocate_control,
};
use eframe::egui::{Response, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use fasticut_ui::import_tile::{ImportTileAppearance, paint};

/// Выделяем один настоящий control; компактный режим сохраняет тот же import intent.
pub fn import_tile(ui: &mut Ui, availability: Availability, config: &AppConfig) -> Response {
    let metrics = &config.widget_layout.import_tile;
    let width = ui.available_width().max(0.0);
    let response = allocate_control(
        ui,
        Vec2::new(width, metrics.height_for_width(width)),
        Sense::click(),
        availability,
    );
    let state = ControlState::of(&response, Selection::Normal, availability);
    let style = ControlStyle::raised(&config.theme);
    paint(
        ui.painter(),
        response.rect,
        metrics,
        ImportTileAppearance {
            title: crate::ui::notices::LIBRARY_IMPORT_LABEL,
            hint: crate::ui::notices::LIBRARY_IMPORT_HINT,
            fill: style.fill(state),
            title_color: style.text(state),
            hint_color: config.theme.text_secondary,
            // Цвет акцента не обходит Availability: недоступное действие остаётся тусклым.
            icon_color: if availability.is_enabled() {
                config.theme.accent
            } else {
                config.theme.text_disabled
            },
        },
    );
    draw_focus_ring(
        ui,
        response.rect,
        metrics.corner_radius as f32,
        state,
        config,
    );
    response.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            availability.is_enabled(),
            accessible_label(crate::ui::notices::LIBRARY_IMPORT_LABEL, availability),
        )
    });
    response.on_hover_text(
        availability
            .reason()
            .unwrap_or(crate::ui::notices::LIBRARY_IMPORT_HINT),
    )
}
