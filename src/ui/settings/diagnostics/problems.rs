//! Что считать бедой, сколько времени вокруг неё беречь и что при этом снимать изнутри.
use super::{
    DiagnosticsAction, DiagnosticsView,
    recording::{Unit, amount, count, length},
    words,
};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    ui::settings::rows::{hint, row, switch, ticked, wide},
    widgets::{
        button::{ButtonLook, labelled_button},
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        segmented::segmented,
    },
    workspace::BlackBoxSettings,
};
use egui::Ui;
use recorder::{CapturePoint, TriggerKind, WhenFull, bounds};
use std::collections::BTreeSet;

/// Признаки беды и то, что вокруг неё останется.
pub(super) fn moments(ui: &mut Ui, config: &AppConfig, wanted: &mut BlackBoxSettings) {
    let own = &mut wanted.triggers;
    ui.colored_label(config.theme.text_secondary, words::PROBLEMS);
    problem(ui, config, "An error", &mut own.error.enabled, |_| {});
    let late = &mut own.long_frame;
    problem(ui, config, "A late frame", &mut late.enabled, |knob| {
        let limits = bounds::THRESHOLD;
        let over = &mut late.over;
        length(
            knob,
            config,
            "Late by at least",
            Unit::MILLISECONDS,
            limits,
            over,
        );
    });
    let apart = &mut own.desynchronization;
    let label = "Picture and sound apart";
    problem(ui, config, label, &mut apart.enabled, |knob| {
        let limits = bounds::THRESHOLD;
        let over = &mut apart.over;
        length(
            knob,
            config,
            "Apart by at least",
            Unit::MILLISECONDS,
            limits,
            over,
        );
    });
    let shortage = &mut own.memory_shortage;
    let label = "Video memory almost full";
    problem(ui, config, label, &mut shortage.enabled, |knob| {
        let limits = bounds::PERCENT;
        let over = &mut shortage.over_percent;
        count(knob, config, "Memory taken", "%", limits, over);
    });
    let label = "A device is lost";
    problem(ui, config, label, &mut own.device_lost.enabled, |_| {});

    ui.add_space(6.0);
    row(ui, config, "Keep around it", |knob| {
        let limits = bounds::WINDOW;
        let label = "Seconds before a problem";
        let before = &mut own.before;
        length(knob, config, label, Unit::SECONDS, limits.clone(), before);
        knob.colored_label(config.theme.text_secondary, "before and");
        let label = "Seconds after a problem";
        length(knob, config, label, Unit::SECONDS, limits, &mut own.after);
        knob.colored_label(config.theme.text_secondary, "after");
    });
    hint(ui, config, words::AROUND);
    row(ui, config, "Moments at once", |knob| {
        let limits = bounds::FRAGMENTS;
        let label = "Moments at once";
        count(knob, config, label, "", limits, &mut own.most_fragments);
    });
    row(ui, config, "When there is no room", |knob| {
        wide(knob, super::SEGMENTS_WIDTH, |knob| {
            let choices = [
                (WhenFull::ReplaceAutomatic, "Replace the oldest"),
                (WhenFull::KeepAll, "Skip the new one"),
            ];
            segmented(knob, &choices, &mut own.when_full, config);
        });
    });
    hint(ui, config, words::NO_ROOM);
    row(ui, config, "The button keeps the last", |knob| {
        let limits = BlackBoxSettings::KEEP_LAST_LIMITS;
        let limits = u64::from(*limits.start())..=u64::from(*limits.end());
        let label = "The button keeps the last";
        count(
            knob,
            config,
            label,
            " s",
            limits,
            &mut wanted.keep_last_seconds,
        );
    });
}

/// Тумблер одного признака и, пока он включён, его порог.
fn problem(
    ui: &mut Ui,
    config: &AppConfig,
    label: &str,
    is_on: &mut bool,
    threshold: impl FnOnce(&mut Ui),
) {
    row(ui, config, label, |knob| {
        let now = Selection::of(*is_on);
        let ready = Availability::enabled();
        if toggle_switch_with(knob, now, label, ready, config).clicked() {
            *is_on = !*is_on;
        }
        if *is_on {
            threshold(knob);
        }
    });
}

/// Глубокий захват: всё в нём выключено, пока человек не попросит сам.
pub(super) fn captures(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DiagnosticsView,
    wanted: &mut BlackBoxSettings,
    asked: &mut Vec<DiagnosticsAction>,
) {
    ui.colored_label(config.theme.text_secondary, words::CAPTURES);
    let is_recording = view.is_recording();
    row(ui, config, "The frame on screen", |knob| {
        let ready = if !is_recording {
            Availability::disabled("Nothing is being recorded")
        } else if view.captures.taking > 0 {
            Availability::disabled("Taking pictures")
        } else {
            Availability::enabled()
        };
        let look = ButtonLook::Raised;
        if labelled_button(knob, None, "Take it apart now", look, ready, config)
            .leads_to(&["diagnostics.capture"])
            .clicked()
        {
            asked.push(DiagnosticsAction::CaptureNow);
        }
    });
    hint(ui, config, &words::capturing(&view.captures));

    let own = &mut wanted.captures;
    let before = "Keep the last frames ready";
    if switch(ui, config, before, own.enabled) {
        own.enabled = !own.enabled;
    }
    hint(ui, config, words::READY_FRAMES);
    ui.colored_label(config.theme.text_primary, "Take pictures by itself after");
    ticks(
        ui,
        config,
        &mut own.on_trouble,
        TriggerKind::ALL,
        words::taken_after,
    );
    ui.add_space(6.0);
    ui.colored_label(config.theme.text_primary, "What to take");
    ticks(ui, config, &mut own.points, CapturePoint::ALL, words::point);
    ui.add_space(6.0);
    row(ui, config, "Frames", |knob| {
        let limits = bounds::CAPTURED_FRAMES;
        let label = "Frames before";
        let frames = &mut own.before_frames;
        count(knob, config, label, "", limits.clone(), frames);
        knob.colored_label(config.theme.text_secondary, "before and");
        let label = "Frames after";
        count(knob, config, label, "", limits, &mut own.after_frames);
        knob.colored_label(config.theme.text_secondary, "after");
    });
    row(ui, config, "Sound", |knob| {
        let limits = bounds::CAPTURED_SOUND;
        let unit = Unit::SECONDS;
        let label = "Sound before";
        let sound = &mut own.sound_before;
        length(knob, config, label, unit, limits.clone(), sound);
        knob.colored_label(config.theme.text_secondary, "before and");
        let label = "Sound after";
        length(knob, config, label, unit, limits, &mut own.sound_after);
        knob.colored_label(config.theme.text_secondary, "after");
    });
    row(ui, config, "Longest side", |knob| {
        let limits = bounds::LONGEST_SIDE;
        let label = "Longest side";
        count(knob, config, label, " px", limits, &mut own.longest_side);
    });
    row(ui, config, "Numbers of one simulation", |knob| {
        let limits = bounds::NUMBERS_BYTES;
        let label = "Numbers of one simulation";
        let bytes = &mut own.numbers_bytes;
        amount(knob, config, label, Unit::KILOBYTES, limits, bytes);
    });
    row(ui, config, "All of it up to", |knob| {
        let limits = bounds::CAPTURE_BYTES;
        let label = "All of it up to";
        let bytes = &mut own.memory_bytes;
        amount(knob, config, label, Unit::MEGABYTES, limits, bytes);
    });
    hint(ui, config, words::CAPTURE_ROOM);
}

/// Галочки по одной на вид.
fn ticks<Kind: Copy + Ord>(
    ui: &mut Ui,
    config: &AppConfig,
    chosen: &mut BTreeSet<Kind>,
    all: &[Kind],
    name: fn(Kind) -> &'static str,
) {
    for kind in all {
        ui.horizontal(|line| {
            let is_on = chosen.contains(kind);
            if !ticked(line, config, name(*kind), is_on) {
                return;
            }
            if is_on {
                chosen.remove(kind);
            } else {
                chosen.insert(*kind);
            }
        });
    }
}
