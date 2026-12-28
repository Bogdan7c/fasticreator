//! Столбцы ряда инспектора: «название, ползунок, число, место под ключ».
//!
//! В широкой панели названия стоят в столбце одной ширины. В узкой первым уступает ползунок,
//! потом название: число и ромбик ключа всегда остаются внутри панели.

use super::rows::{FIELD_WIDTH, LABEL_WIDTH, RIGHT_MARGIN};
use crate::config::AppConfig;
use egui::Ui;

/// Ширина столбца названий в ряду шириной `row_width`.
pub(super) fn label_width(ui: &Ui, row_width: f32, config: &AppConfig) -> f32 {
    let layout = &config.layout.inspector_rows;
    // Между названием, ползунком, числом и правым полем — два промежутка сверх самого поля.
    let taken = FIELD_WIDTH + RIGHT_MARGIN + 2.0 * ui.spacing().item_spacing.x;
    (row_width - taken - layout.roomy_slider).clamp(layout.narrowest_label, LABEL_WIDTH)
}

/// Ширина ползунка, которому осталось `room`. `None` — он бы вытолкнул число за панель,
/// и в ряду остаётся одно число: его тоже можно тянуть мышью.
pub(super) fn slider_width(room: f32, widest: f32, config: &AppConfig) -> Option<f32> {
    let shortest = config.layout.inspector_rows.shortest_slider;
    (room >= shortest).then(|| room.min(widest))
}
