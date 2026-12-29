//! Как рисовать плавные кадры.
use super::{
    SettingsAction, SettingsView,
    rows::{hint, number, row, switch, wide},
};
use crate::preferences::touched::Touched;
use crate::{config::AppConfig, widgets::segmented::segmented, workspace::SmoothSettings};
use egui::Ui;

/// Размеры, которые выбирают чаще всего; любой другой набирают рядом.
const DETAILS: [(u32, &str); 3] = [(960, "Fast"), (1280, "Balanced"), (1920, "Best")];

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let current = view.settings.smooth_motion;
    let mut wanted: SmoothSettings = current;
    row(ui, config, "Motion detail", |knob| {
        wide(knob, 260.0, |knob| {
            segmented(knob, &DETAILS, &mut wanted.detail, config);
        });
        let limits = SmoothSettings::DETAILS;
        number(
            knob,
            config,
            "Motion detail",
            " px",
            limits,
            &mut wanted.detail,
        );
    });
    hint(
        ui,
        config,
        "How closely the network looks for motion. New frames keep the full resolution of the clip.",
    );
    row(ui, config, "Motion blur", |knob| {
        let mut shutter = wanted.shutter.round() as u32;
        number(knob, config, "Motion blur", "%", 0..=100, &mut shutter);
        // Дробь из файла не теряется, пока число не тронули.
        if shutter != wanted.shutter.round() as u32 {
            wanted.shutter = shutter as f32;
        }
    });
    hint(
        ui,
        config,
        "Blurs sped-up clips the way an open shutter does. 50% looks like film.",
    );
    row(ui, config, "Blur frames", |knob| {
        let limits = SmoothSettings::SAMPLES;
        number(knob, config, "Blur frames", "", limits, &mut wanted.samples);
    });
    hint(
        ui,
        config,
        "More frames make the blur softer and take longer.",
    );
    if switch(ui, config, "Find cuts inside clips", wanted.find_cuts) {
        wanted.find_cuts = !wanted.find_cuts;
    }
    hint(ui, config, "Nothing is drawn between two different shots.");
    row(ui, config, "Skip repeated frames", |knob| {
        let limits = SmoothSettings::REPEATS;
        let repeats = &mut wanted.repeats;
        number(
            knob,
            config,
            "Skip repeated frames",
            " in a row",
            limits,
            repeats,
        );
    });
    hint(
        ui,
        config,
        "For video that was converted from fewer frames. A longer stop stays a stop.",
    );
    let touched = Touched::between(current, wanted);
    actions.extend(touched.map(SettingsAction::SetSmoothMotion));
}
