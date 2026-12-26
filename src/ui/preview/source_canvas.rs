//! Источник вещества на картинке: стрелка показывает, куда бьёт струя и как быстро, а поперечная черта — какой она ширины.
use super::{
    path_canvas::Stage,
    physics_canvas::{arrow, knob_at, number, on_screen},
};
use crate::{
    editor::EditorAction,
    model::{
        clip_style::ClipStyle,
        mask::MaskVector,
        physics::{ComesFrom, Physics, PhysicsKnob},
    },
    state::{UiState, physics_desk::ForceHold},
};
use egui::{Stroke, Ui};

/// Стрелка такой длины, какой путь струя пролетает за это время, в секундах.
const ARROW_SECONDS: f32 = 0.4;

pub(super) fn show(
    ui: &Ui,
    stage: &Stage<'_>,
    state: &mut UiState,
    physics: &Physics,
    actions: &mut Vec<EditorAction>,
) {
    // У коробки есть рамка самого клипа, а чужую форму обводит её хозяин.
    if physics.comes_from() != ComesFrom::Stream {
        return;
    }
    let shown = stage.clip.shown_style_at(stage.at, stage.sights);
    let middle = shown.middle();
    let turn = number(stage, physics, PhysicsKnob::Aim) + shown.rotation;
    let long = number(stage, physics, PhysicsKnob::JetSpeed) * ARROW_SECONDS;
    let half = number(stage, physics, PhysicsKnob::JetWidth) * shown.scale_y() / 200.0;
    let tip = middle.plus(MaskVector::new(long, 0.0).turned(turn));
    let sides = [-half, half].map(|aside| middle.plus(MaskVector::new(0.0, aside).turned(turn)));
    let theme = &stage.config.theme;
    let ends = sides.map(|place| on_screen(stage, place));
    for (width, ink) in [(5.0, theme.overlay_bg), (3.0, theme.accent)] {
        stage.painter.line_segment(ends, Stroke::new(width, ink));
    }
    arrow(
        stage,
        on_screen(stage, middle),
        on_screen(stage, tip),
        theme.accent,
    );
    knob_at(
        ui,
        stage,
        state,
        (sides[1], ForceHold::JetSide, "Stream width"),
        actions,
    );
    knob_at(
        ui,
        stage,
        state,
        (tip, ForceHold::Jet, "Stream arrow"),
        actions,
    );
}

/// Ручки, при которых то, что держит рука, стоит на `way` от середины источника.
pub(super) fn led(shown: &ClipStyle, hold: ForceHold, way: MaskVector) -> Vec<(PhysicsKnob, f32)> {
    if hold == ForceHold::JetSide {
        let grown = (shown.scale_y() / 100.0).max(0.01);
        return vec![(PhysicsKnob::JetWidth, (way.length() * 2.0 / grown).round())];
    }
    let speed = (way.length() / ARROW_SECONDS).round();
    let mut changes = vec![(PhysicsKnob::JetSpeed, speed)];
    // У струи, которая стоит, нет и направления.
    if speed > 0.0 {
        let degrees = way.y.atan2(way.x).to_degrees() - shown.rotation;
        changes.push((PhysicsKnob::Aim, degrees.round()));
    }
    changes
}
