//! Как убирать шум.
use super::{
    SettingsAction, SettingsView,
    rows::{hint, number, row},
};
use crate::preferences::touched::Touched;
use crate::{config::AppConfig, workspace::NoiseSettings};
use egui::Ui;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let current = view.settings.noise;
    let mut wanted = current;
    row(ui, config, "Neighboring frames", |knob| {
        let limits = NoiseSettings::FRAMES;
        let frames = &mut wanted.frames;
        number(
            knob,
            config,
            "Neighboring frames",
            " each side",
            limits,
            frames,
        );
    });
    hint(
        ui,
        config,
        "Noise differs in every frame, the subject does not. More frames clean better and take longer.",
    );
    row(ui, config, "Starting strength", |knob| {
        let mut strength = u32::from(wanted.strength);
        let limits = NoiseSettings::STRENGTHS;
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
        "Used when you turn on “Remove noise”. Less than 100% keeps some of the grain.",
    );
    let touched = Touched::between(current, wanted);
    actions.extend(touched.map(SettingsAction::SetNoise));
}
