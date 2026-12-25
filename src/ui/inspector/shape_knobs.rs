//! Строки кривой, градиента и сетки: название сверху, редактор под ним во всю ширину.
use super::{
    color_button::{Alpha, color_button},
    color_tools::{below, beside, follow, line_color, title_row},
    knobs::{KnobPanel, Row, choice_menu, plain_row},
    rows::Edits,
};
use crate::widgets::shapes::{CurveView, curve_points, gradient_stops, grid_nodes, selected_stop};
use egui::{Color32, Ui};
use property::{
    Curve, CurveKnob, Form, FormKnob, Gradient, GradientKnob, Grid, GridKnob, Knob, KnobValue,
    Opacity,
};

pub(super) fn curve_row(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    kind: &CurveKnob,
    curve: &Curve,
    edits: &mut Edits,
) -> Row {
    let (reset, key_slot) = title_row(ui, panel, knob);
    let behind = beside(panel, knob);
    let view = CurveView {
        label: knob.name(),
        curve,
        at_rest: kind.at_rest(),
        limits: kind.limits(),
        axis: kind.axis(),
        color: kind.color().map(line_color),
        behind: &behind,
    };
    let edit = below(ui, |ui| {
        curve_points(ui, &view, panel.availability, panel.config)
    });
    follow(&edit, knob, edits);
    Row {
        edited: reset.or(edit.changed.map(KnobValue::Curve)),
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

/// Вид фигуры — списком. Точки пути правят в кадре, а здесь видно, сколько их.
pub(super) fn form_row(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    kind: &FormKnob,
    current: &Form,
) -> Row {
    match (kind, current.nearest()) {
        (FormKnob::Named(choice), Form::Named(name)) => {
            let (chosen, key_slot) = choice_menu(ui, panel, knob, choice, *name);
            Row {
                edited: chosen.map(|name| KnobValue::Form(Form::Named(name))),
                key_slot,
            }
        }
        _ => {
            let ((), key_slot) = plain_row(ui, panel, knob, |line| {
                let color = panel.config.theme.text_secondary;
                line.label(egui::RichText::new(points_text(current)).color(color));
            });
            Row {
                edited: None,
                key_slot,
            }
        }
    }
}

/// Сколько у пути точек. Между путями с разным их числом браться не за что, и видно почему: «3 → 4».
fn points_text(form: &Form) -> String {
    match form {
        Form::Named(_) => String::new(),
        Form::Drawn(points) => points.len().to_string(),
        Form::Between(passage) => {
            let (from, to) = (points_text(&passage.from), points_text(&passage.to));
            if from == to {
                from
            } else {
                format!("{from} → {to}")
            }
        }
    }
}
