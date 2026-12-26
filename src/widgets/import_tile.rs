//! Input/focus адаптер Import tile; общие метрики и painter живут в fasticreator-ui.

use crate::config::AppConfig;
use crate::widgets::chrome::draw_focus_ring;
use crate::widgets::control::{
    Availability, ControlState, ControlStyle, Selection, accessible_label, allocate_control,
};
use egui::{Response, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use fasticreator_ui::import_tile::{ImportTileAppearance, paint};

/// Что написано на плитке: слова знает панель, а не виджет.
#[derive(Debug, Clone, Copy)]
pub struct ImportTileWords<'a> {
    pub title: &'a str,
    pub hint: &'a str,
}

/// Выделяем один настоящий control; компактный режим сохраняет тот же import intent.
pub fn import_tile(
    ui: &mut Ui,
    words: ImportTileWords<'_>,
    availability: Availability,
    config: &AppConfig,
) -> Response {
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
            title: words.title,
            hint: words.hint,
            fill: style.fill(state),
            title_color: style.text(state),
            hint_color: config.theme.text_secondary,
            // Цвет акцента не обходит Availability: недоступное действие остаётся тусклым.
            icon_color: if availability.is_enabled() {
                config.theme.text_primary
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
            accessible_label(words.title, availability),
        )
    });
    response.on_hover_text(availability.reason().unwrap_or(words.hint))
}
