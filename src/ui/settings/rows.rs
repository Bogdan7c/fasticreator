//! Строки окна настроек: слева подпись, справа ручка, под ней короткое пояснение.
use crate::{
    config::AppConfig,
    widgets::{
        chrome::toggle_switch_with,
        control::{Availability, Selection},
    },
};
use egui::{Align, Layout, Ui, Vec2};

const LABEL_WIDTH: f32 = 170.0;
const HEIGHT: f32 = 32.0;

/// Строка с ручкой, которую рисует вызывающий.
pub(super) fn row(ui: &mut Ui, config: &AppConfig, label: &str, knob: impl FnOnce(&mut Ui)) {
    let line = Layout::left_to_right(Align::Center);
    let size = Vec2::new(ui.available_width(), HEIGHT);
    ui.allocate_ui_with_layout(size, line, |row| {
        row.allocate_ui_with_layout(Vec2::new(LABEL_WIDTH, HEIGHT), line, |cell| {
            cell.set_min_width(LABEL_WIDTH);
            cell.colored_label(config.theme.text_primary, label);
        });
        knob(row);
    });
}

/// Пояснение под ручкой.
pub(super) fn hint(ui: &mut Ui, config: &AppConfig, text: &str) {
    ui.horizontal(|line| {
        line.add_space(LABEL_WIDTH + line.spacing().item_spacing.x);
        line.vertical(|text_column| {
            text_column.colored_label(config.theme.text_secondary, text);
        });
    });
    ui.add_space(6.0);
}

/// Строка с тумблером. Отвечает, щёлкнули ли по нему.
pub(super) fn switch(ui: &mut Ui, config: &AppConfig, label: &str, is_on: bool) -> bool {
    let mut is_clicked = false;
    row(ui, config, label, |knob| {
        let on = Selection::of(is_on);
        let switch = toggle_switch_with(knob, on, label, Availability::enabled(), config);
        is_clicked = switch.clicked();
    });
    is_clicked
}

/// Ручка заданной ширины: сегменты сами занимают всё место, которое им дали.
pub(super) fn wide(ui: &mut Ui, width: f32, knob: impl FnOnce(&mut Ui)) {
    let size = Vec2::new(width.min(ui.available_width()), HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |place| {
        place.set_max_width(size.x);
        knob(place);
    });
}
