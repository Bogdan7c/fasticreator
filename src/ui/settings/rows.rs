//! Строки окна настроек: слева подпись, справа ручка, под ней короткое пояснение.
use crate::{
    config::AppConfig,
    widgets::{
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
    },
};
use egui::{Align, Layout, Ui, Vec2};
use std::ops::RangeInclusive;

const LABEL_WIDTH: f32 = 170.0;
const HEIGHT: f32 = 32.0;
const NUMBER_WIDTH: f32 = 84.0;

/// Строка с ручкой, которую рисует вызывающий.
pub(in crate::ui) fn row(ui: &mut Ui, config: &AppConfig, label: &str, knob: impl FnOnce(&mut Ui)) {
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

/// Строка во всю ширину, где подписи и кнопки разной высоты стоят по одной середине.
pub(in crate::ui) fn line(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    let size = Vec2::new(ui.available_width(), HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), content);
}

/// Пояснение под ручкой.
pub(in crate::ui) fn hint(ui: &mut Ui, config: &AppConfig, text: &str) {
    ui.horizontal(|line| {
        line.add_space(LABEL_WIDTH + line.spacing().item_spacing.x);
        line.vertical(|text_column| {
            text_column.colored_label(config.theme.text_secondary, text);
        });
    });
    ui.add_space(6.0);
}

/// Строка с тумблером. Отвечает, щёлкнули ли по нему.
pub(in crate::ui) fn switch(ui: &mut Ui, config: &AppConfig, label: &str, is_on: bool) -> bool {
    let mut is_clicked = false;
    row(ui, config, label, |knob| {
        let on = Selection::of(is_on);
        let switch = toggle_switch_with(knob, on, label, Availability::enabled(), config);
        is_clicked = switch.clicked();
    });
    is_clicked
}

/// Поле с целым числом. Границы держит оно само.
pub(in crate::ui) fn number(
    ui: &mut Ui,
    config: &AppConfig,
    label: &'static str,
    suffix: &'static str,
    limits: RangeInclusive<u32>,
    current: &mut u32,
) {
    let spec = NumberSpec::new(label, label)
        .range(f64::from(*limits.start())..=f64::from(*limits.end()))
        .suffix(suffix)
        .width(NUMBER_WIDTH);
    let value = NumberValue::Single(f64::from(*current));
    let field = NumberField::new(spec, value, config);
    if let NumberEdit::Changed(number) = field.show(ui, Availability::enabled()).edit {
        *current = number as u32;
    }
}

/// Ручка заданной ширины: сегменты сами занимают всё место, которое им дали.
pub(in crate::ui) fn wide(ui: &mut Ui, width: f32, knob: impl FnOnce(&mut Ui)) {
    let size = Vec2::new(width.min(ui.available_width()), HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |place| {
        place.set_max_width(size.x);
        knob(place);
    });
}
