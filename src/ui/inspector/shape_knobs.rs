//! Строки кривой, градиента и сетки: название сверху, редактор под ним во всю ширину.
use super::{
    color_button::{Alpha, color_button},
    knobs::{KnobPanel, Row, plain_row},
    rows::{Edits, RIGHT_MARGIN},
};
use crate::widgets::shapes::{ShapeEdit, curve_points, gradient_stops, grid_nodes, selected_stop};
use effect_catalog::{
    Curve, CurveKnob, Gradient, GradientKnob, Grid, GridKnob, Knob, KnobValue, Opacity,
};
use egui::{Color32, Ui};

pub(super) fn curve_row(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    limits: &CurveKnob,
    curve: &Curve,
    edits: &mut Edits,
) -> Row {
    let ((), key_slot) = plain_row(ui, panel, knob, |_| ());
    let edit = below(ui, |ui| {
        let (limits, name) = (limits.limits(), knob.name());
        curve_points(ui, name, curve, limits, panel.availability, panel.config)
    });
    edits.drag.follow(&edit.response);
    Row {
        edited: edit.changed.map(KnobValue::Curve),
        key_slot,
    }
}

pub(super) fn gradient_row(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    colours: &GradientKnob,
    gradient: &Gradient,
    edits: &mut Edits,
) -> Row {
    let alpha = match colours.opacity() {
        Opacity::Solid => Alpha::Opaque,
        Opacity::Adjustable => Alpha::OnlyBlend,
    };
    let selection = ui.make_persistent_id("selected-stop");
    let selected = selected_stop(ui, selection, gradient);
    let (repainted, key_slot) = plain_row(ui, panel, knob, |line| {
        let mut stops = gradient.stops().to_vec();
        let stop = stops.get_mut(selected)?;
        let [red, green, blue, opacity] = stop
            .color
            .map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
        let shown = Color32::from_rgba_unmultiplied(red, green, blue, opacity);
        let label = format!("{} color", knob.name());
        let drag = &mut edits.drag;
        let picked = color_button(line, &label, shown, alpha, panel.availability, drag)?;
        let parts = picked.to_srgba_unmultiplied();
        stop.color = parts.map(|part| f32::from(part) / 255.0);
        Gradient::new(stops)
    });
    let edit = below(ui, |ui| {
        let name = knob.name();
        gradient_stops(
            ui,
            name,
            selection,
            gradient,
            panel.availability,
            panel.config,
        )
    });
    edits.drag.follow(&edit.response);
    Row {
        edited: repainted.or(edit.changed).map(KnobValue::Gradient),
        key_slot,
    }
}

pub(super) fn grid_row(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    limits: &GridKnob,
    grid: &Grid,
    edits: &mut Edits,
) -> Row {
    let ((), key_slot) = plain_row(ui, panel, knob, |_| ());
    let edit = below(ui, |ui| {
        let (limits, name) = (limits.limits(), knob.name());
        let aspect = panel.frame_aspect;
        grid_nodes(
            ui,
            name,
            grid,
            limits,
            aspect,
            panel.availability,
            panel.config,
        )
    });
    edits.drag.follow(&edit.response);
    Row {
        edited: edit.changed.map(KnobValue::Grid),
        key_slot,
    }
}

/// Редактор на всю ширину панели, кроме поля справа.
fn below<T>(ui: &mut Ui, editor: impl FnOnce(&mut Ui) -> ShapeEdit<T>) -> ShapeEdit<T> {
    let width = ui.available_width() - RIGHT_MARGIN;
    let shown = ui.vertical(|ui| {
        ui.set_width(width);
        editor(ui)
    });
    shown.inner
}
