//! Как прибавлять детали.
use super::{
    SettingsAction, SettingsView,
    rows::{hint, number, row, wide},
};
use crate::preferences::touched::Touched;
use crate::{config::AppConfig, widgets::segmented::segmented, workspace::DetailSettings};
use egui::Ui;
use media_engine::detail::{DetailQuality, DetailSize};

const SIZES: [(DetailSize, &str); 3] = [
    (DetailSize::Same, "Same"),
    (DetailSize::Double, "2x"),
    (DetailSize::Quadruple, "4x"),
];
const QUALITIES: [(DetailQuality, &str); 2] =
    [(DetailQuality::Fast, "Fast"), (DetailQuality::Best, "Best")];
const CHOICE_WIDTH: f32 = 200.0;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let current = view.settings.detail;
    let mut wanted = current;
    row(ui, config, "Starting resolution", |knob| {
        wide(knob, CHOICE_WIDTH, |knob| {
            segmented(knob, &SIZES, &mut wanted.size, config);
        });
    });
    row(ui, config, "Starting quality", |knob| {
        wide(knob, CHOICE_WIDTH, |knob| {
            segmented(knob, &QUALITIES, &mut wanted.quality, config);
        });
    });
    row(ui, config, "Starting strength", |knob| {
        let mut strength = u32::from(wanted.strength);
        let limits = DetailSettings::STRENGTHS;
        number(
            knob,
            config,
            "Starting strength",
            "%",
            limits,
            &mut strength,
        );
        wanted.strength = strength.min(100) as u8;
    });
    hint(
        ui,
        config,
        "Used when you turn on “Restore detail”. Each clip keeps its own choice after that.",
    );
    row(ui, config, "Calm flicker", |knob| {
        let limits = DetailSettings::CALMS;
        number(
            knob,
            config,
            "Calm flicker",
            " frames",
            limits,
            &mut wanted.calm,
        );
    });
    hint(
        ui,
        config,
        "New detail trembles a little from frame to frame. This many frames on each side calm it. 0 leaves it as drawn.",
    );
    row(ui, config, "Longest side", |knob| {
        let limits = DetailSettings::SIDES;
        number(
            knob,
            config,
            "Longest side",
            " px",
            limits,
            &mut wanted.longest,
        );
    });
    hint(
        ui,
        config,
        "The picture never grows past this. Smaller is faster and takes less disk space.",
    );
    hint(
        ui,
        config,
        "Networks: 2xNomosUni compact and 4xNomos2 RealPLKSR by Philip Hofmann (CC BY 4.0), realesr-general by Xintao Wang and others (BSD 3-Clause).",
    );
    let touched = Touched::between(current, wanted);
    actions.extend(touched.map(SettingsAction::SetDetail));
}
