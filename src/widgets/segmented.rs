//! Переключатель из соседних сегментов: выбран всегда ровно один.

use egui::{
    Align2, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
};

use crate::config::AppConfig;
use crate::theme::shape::{CONTROL_RADIUS, SMALL_RADIUS};
use crate::widgets::chrome::draw_focus_ring;
use crate::widgets::control::{Availability, ControlState, ControlStyle, Selection};

pub const HEIGHT: f32 = 28.0;
/// Зазор между дорожкой и выбранным сегментом.
const INSET: f32 = 2.0;

/// Радиус точки у сегмента, за которым что-то настроено.
const MARK_RADIUS: f32 = 2.0;

/// Есть ли за сегментом настройки, отличные от заводских.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    None,
    /// Точка рядом с названием.
    Changed,
}

/// Рисует сегменты во всю ширину места и записывает выбранный в `current`.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    choices: &[(T, &str)],
    current: &mut T,
    config: &AppConfig,
) {
    let choices = choices
        .iter()
        .map(|(value, label)| (*value, *label, Mark::None));
    segmented_with_marks(ui, &choices.collect::<Vec<_>>(), current, config);
}

/// То же, а настроенные сегменты отмечены точкой: видно, куда заглянуть.
pub fn segmented_with_marks<T: Copy + PartialEq>(
    ui: &mut Ui,
    choices: &[(T, &str, Mark)],
    current: &mut T,
    config: &AppConfig,
) {
    let theme = &config.theme;
    let size = Vec2::new(ui.available_width(), HEIGHT);
    let (track, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(track, CONTROL_RADIUS, theme.field_bg);
    ui.painter().rect_stroke(
        track,
        CONTROL_RADIUS,
        Stroke::new(1.0, theme.field_border),
        StrokeKind::Inside,
    );
    let inner = track.shrink(INSET);
    let width = inner.width() / choices.len().max(1) as f32;
    // У соседних переключателей бывают одинаковые подписи. Без имени всего ряда один щелчок нажал бы обе кнопки.
    let row = choices.iter().map(|(_, label, _)| *label);
    let row = ui.id().with(("segments", row.collect::<Vec<_>>()));
    for (index, (value, label, mark)) in choices.iter().enumerate() {
        let left = inner.left() + width * index as f32;
        let rect = Rect::from_min_size(
            Pos2::new(left, inner.top()),
            Vec2::new(width, inner.height()),
        );
        let id = row.with(*label);
        let response = ui.interact(rect, id, Sense::click());
        if response.clicked() {
            *current = *value;
        }
        let selection = Selection::of(*current == *value);
        let state = ControlState::of(&response, selection, Availability::enabled());
        if selection.is_selected() {
            ui.painter()
                .rect_filled(rect, SMALL_RADIUS, theme.surface_selected);
        }
        let written = ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(12.0),
            ControlStyle::tab_text(theme).text(state),
        );
        if *mark == Mark::Changed {
            let center = written.right_top() + Vec2::new(MARK_RADIUS * 2.0, MARK_RADIUS * 2.0);
            ui.painter()
                .circle_filled(center, MARK_RADIUS, theme.accent);
        }
        draw_focus_ring(ui, rect, SMALL_RADIUS, state, config);
        response.widget_info(|| {
            WidgetInfo::selected(
                WidgetType::SelectableLabel,
                ui.is_enabled(),
                selection.is_selected(),
                *label,
            )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable as _};

    #[test]
    fn clicking_a_segment_selects_it() {
        let config = AppConfig::default();
        let choices = [(1, "First"), (2, "Second"), (3, "Third")];
        let mut window =
            Harness::new_ui_state(|ui, current| segmented(ui, &choices, current, &config), 1);
        for (value, label) in [(3, "Third"), (2, "Second"), (2, "Second")] {
            window.get_by_label(label).click();
            window.run();
            assert_eq!(*window.state(), value);
        }
    }

    #[test]
    fn a_click_reaches_only_its_own_row_when_labels_repeat() {
        let config = AppConfig::default();
        let draw = |ui: &mut Ui, (edge, tool): &mut (u8, u8)| {
            // Так же вложены ряды инспектора.
            ui.allocate_ui(Vec2::new(200.0, HEIGHT), |row| {
                segmented(row, &[(0, "Soft"), (1, "Hair")], edge, &config);
            });
            ui.allocate_ui(Vec2::new(200.0, HEIGHT), |row| {
                segmented(row, &[(0, "Off"), (1, "Hair")], tool, &config);
            });
        };
        let mut window = Harness::new_ui_state(draw, (0, 0));
        let lower = window.get_all_by_label("Hair").last().unwrap();
        lower.click();
        window.run();
        assert_eq!(*window.state(), (0, 1));
    }
}
