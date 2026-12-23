//! Ряд цветных кружков: выбран всегда ровно один.
use super::{
    chrome::draw_focus_ring,
    control::{Availability, ControlState, Selection},
    segmented::Mark,
};
use crate::config::AppConfig;
use egui::{Color32, Id, Rect, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType};

const HEIGHT: f32 = 30.0;
const RADIUS: f32 = 8.0;
/// Просвет между кружком и кольцом выбранного.
const RING: f32 = 3.5;
const MARK_RADIUS: f32 = 2.0;

pub struct Swatch<'a, T> {
    pub value: T,
    pub label: &'a str,
    pub color: Color32,
    pub mark: Mark,
}

/// Рисует кружки во всю ширину места и записывает выбранный в `current`.
pub fn swatches<T: Copy + PartialEq + std::hash::Hash + std::fmt::Debug>(
    ui: &mut Ui,
    choices: &[Swatch<'_, T>],
    current: &mut T,
    config: &AppConfig,
) {
    let theme = &config.theme;
    let size = Vec2::new(ui.available_width(), HEIGHT);
    let (row, _) = ui.allocate_exact_size(size, Sense::hover());
    let width = row.width() / choices.len().max(1) as f32;
    for (index, choice) in choices.iter().enumerate() {
        let left = row.left() + width * index as f32;
        let place = Rect::from_min_size(egui::pos2(left, row.top()), Vec2::new(width, HEIGHT));
        let id: Id = ui.id().with(("swatch", choice.value));
        let response = ui.interact(place, id, Sense::click());
        if response.clicked() {
            *current = choice.value;
        }
        let selection = Selection::of(*current == choice.value);
        let state = ControlState::of(&response, selection, Availability::enabled());
        let center = place.center();
        let painter = ui.painter();
        painter.circle_filled(center, RADIUS, choice.color);
        if selection.is_selected() || response.hovered() {
            let color = if selection.is_selected() {
                theme.text_primary
            } else {
                theme.text_disabled
            };
            painter.circle_stroke(center, RADIUS + RING, Stroke::new(1.5, color));
        }
        if choice.mark == Mark::Changed {
            let corner = center + Vec2::new(RADIUS + RING, -RADIUS - MARK_RADIUS / 2.0);
            painter.circle_filled(corner, MARK_RADIUS, theme.accent);
        }
        draw_focus_ring(ui, place, RADIUS, state, config);
        response.widget_info(|| {
            WidgetInfo::selected(
                WidgetType::SelectableLabel,
                ui.is_enabled(),
                selection.is_selected(),
                choice.label,
            )
        });
        response.on_hover_text(choice.label);
    }
}
