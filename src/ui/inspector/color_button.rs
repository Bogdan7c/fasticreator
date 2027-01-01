//! Кнопка с палитрой, общая для титров и ручек эффектов.

use super::rows::DragLifecycle;
use crate::widgets::control::Availability;
use crate::widgets::spoken;
pub(super) use egui::widgets::color_picker::Alpha;
use egui::{Color32, Ui, widgets::color_picker::color_edit_button_srgba};

/// Новый цвет, если его меняли. Всё, что меняется одним движением мыши, станет одной записью
/// истории.
pub(super) fn color_button(
    ui: &mut Ui,
    label: &str,
    color: Color32,
    alpha: Alpha,
    availability: Availability,
    drag: &mut DragLifecycle,
) -> Option<Color32> {
    let editing_id = ui.make_persistent_id(("color-editing", label));
    let mut picked = color;
    ui.push_id(label, |ui| {
        ui.add_enabled_ui(availability.is_enabled(), |ui| {
            let button = spoken::called(ui, label, |ui| {
                color_edit_button_srgba(ui, &mut picked, alpha)
            });
            button.on_hover_text(label);
        });
    });
    let changed = picked != color;
    let editing = ui.data(|data| data.get_temp::<bool>(editing_id)) == Some(true);
    if changed && !editing {
        drag.started = true;
        ui.data_mut(|data| data.insert_temp(editing_id, true));
    } else if editing && !ui.input(|input| input.pointer.any_down()) {
        drag.finished = true;
        ui.data_mut(|data| data.remove_temp::<bool>(editing_id));
    }
    changed.then_some(picked)
}
