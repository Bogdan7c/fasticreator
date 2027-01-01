//! Оформление букв по частям. Выключенная часть занимает одну строку.
use super::{super::rows::switch_header, rows::TitleRows};
use crate::model::text::{
    PlateShape, SpokenShape, TextEdit, TextInk, TextLayer, TextParameter as Knob,
};
use crate::widgets::deed;
use egui::Ui;

/// Одна часть: её цвет и ручки. Подписи короткие, потому что раздел уже назван.
struct LayerRows {
    layer: TextLayer,
    title: &'static str,
    color: &'static str,
    knobs: &'static [(Knob, &'static str)],
}

const LAYERS: [LayerRows; 6] = [
    LayerRows {
        layer: TextLayer::Gradient,
        title: "Gradient",
        color: "Second color",
        knobs: &[(Knob::GradientAngle, "Angle")],
    },
    LayerRows {
        layer: TextLayer::Outline,
        title: "Outline",
        color: "Color",
        knobs: &[
            (Knob::OutlineWidth, "Width"),
            (Knob::OutlineOpacity, "Opacity"),
        ],
    },
    LayerRows {
        layer: TextLayer::Shadow,
        title: "Shadow",
        color: "Color",
        knobs: &[
            (Knob::ShadowDistance, "Distance"),
            (Knob::ShadowAngle, "Angle"),
            (Knob::ShadowBlur, "Blur"),
            (Knob::ShadowOpacity, "Opacity"),
        ],
    },
    LayerRows {
        layer: TextLayer::Glow,
        title: "Glow",
        color: "Color",
        knobs: &[(Knob::GlowRadius, "Radius"), (Knob::GlowOpacity, "Opacity")],
    },
    LayerRows {
        layer: TextLayer::Plate,
        title: "Background",
        color: "Color",
        knobs: &[
            (Knob::PlatePadding, "Padding"),
            (Knob::PlateRoundness, "Roundness"),
            (Knob::PlateOpacity, "Opacity"),
        ],
    },
    LayerRows {
        layer: TextLayer::Spoken,
        title: "Spoken word",
        color: "Color",
        knobs: &[(Knob::SpokenOpacity, "Opacity")],
    },
];

pub(super) fn show(ui: &mut Ui, rows: &mut TitleRows<'_, '_>) {
    let _ = super::section_header(ui, rows.config, "Fill", None, rows.availability);
    rows.knob(ui, Knob::FillOpacity, "Fill opacity");
    rows.knob(ui, Knob::Blur, "Fill blur");
    for part in &LAYERS {
        ui.push_id(part.title, |ui| show_layer(ui, rows, part));
    }
}

fn show_layer(ui: &mut Ui, rows: &mut TitleRows<'_, '_>, part: &LayerRows) {
    let layer = part.layer;
    let shown = rows.selection.title_style(|style| style.look.is_on(layer));
    // У части титров включено, у части нет: щелчок включает всем.
    let on = shown.single() == Some(&true);
    if deed::leading(ui, rows.led(&["title.set_layer_enabled"]), |ui| {
        switch_header(ui, rows.config, part.title, on, rows.availability)
    }) {
        rows.apply(TextEdit::Switch { layer, on: !on });
    }
    if !on {
        return;
    }
    if layer == TextLayer::Plate {
        deed::leading(ui, rows.led(&["title.set_plate"]), |ui| {
            plate_shape(ui, rows)
        });
    }
    if layer == TextLayer::Spoken {
        deed::leading(ui, rows.led(&["title.set_spoken"]), |ui| {
            spoken_shape(ui, rows)
        });
    }
    rows.color(ui, TextInk::Layer(layer), part.color);
    for (knob, label) in part.knobs {
        rows.knob(ui, *knob, label);
    }
}

/// Как выделять слово. Поля и углы есть только у подложки.
fn spoken_shape(ui: &mut Ui, rows: &mut TitleRows<'_, '_>) {
    let shown = rows.selection.title_style(|style| style.look.spoken.shape);
    let current = shown.single().copied();
    let choices = SpokenShape::ALL.map(|shape| (shape, shape.label()));
    if let Some(shape) = rows.choice(ui, "Highlight", &choices, current) {
        rows.apply(TextEdit::Spoken(shape));
    }
    if current == Some(SpokenShape::Plate) {
        rows.knob(ui, Knob::SpokenPadding, "Padding");
        rows.knob(ui, Knob::SpokenRoundness, "Roundness");
    }
}

fn plate_shape(ui: &mut Ui, rows: &mut TitleRows<'_, '_>) {
    let shown = rows.selection.title_style(|style| style.look.plate.shape);
    let choices = PlateShape::ALL.map(|shape| (shape, shape.label()));
    if let Some(shape) = rows.choice(ui, "Around", &choices, shown.single().copied()) {
        rows.apply(TextEdit::Plate(shape));
    }
}
