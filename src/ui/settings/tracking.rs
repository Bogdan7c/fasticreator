//! Когда нейросеть помогает искать предметы.
use super::{
    SettingsAction, SettingsView,
    models::model_choice,
    rows::{hint, row, wide},
};
use crate::{
    config::AppConfig,
    state::track_tool::NetworkView,
    ui::{inspector::TrackRequest, notices},
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        segmented::segmented,
    },
    workspace::{NetworkUse, TrackingSettings},
};
use egui::Ui;

/// Реже одного раза в секунду сеть уже ничего не спасает.
const MOST_FRAMES: f64 = 30.0;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let current = &view.settings.tracking;
    let mut wanted: TrackingSettings = current.clone();
    row(ui, config, "Neural network", |knob| {
        wide(knob, 380.0, |knob| {
            let choices = [
                (NetworkUse::Off, "Off"),
                (NetworkUse::WhenInDoubt, "In doubt"),
                (NetworkUse::Regular, "Regularly"),
                (NetworkUse::EveryFrame, "Every frame"),
            ];
            segmented(knob, &choices, &mut wanted.network, config);
        });
    });
    hint(ui, config, explained(wanted.network));
    if wanted.network == NetworkUse::Regular {
        row(ui, config, "Look every", |knob| {
            let spec = NumberSpec::new("settings_every_frames", "Look every")
                .range(1.0..=MOST_FRAMES)
                .suffix(" frames")
                .width(84.0);
            let value = NumberValue::Single(f64::from(wanted.every_frames));
            let field = NumberField::new(spec, value, config);
            if let NumberEdit::Changed(frames) = field.show(knob, Availability::enabled()).edit {
                // Поле уже держит число в своих границах.
                wanted.every_frames = frames as u32;
            }
        });
    }
    let models = [
        ("Object model", &view.models.tracking, &mut wanted.model),
        ("Surface model", &view.models.surfaces, &mut wanted.surfaces),
    ];
    for (label, known, chosen) in models {
        model_choice(ui, config, label, known, chosen);
    }
    if wanted != *current {
        actions.push(SettingsAction::SetTracking(wanted));
    }
    network(ui, config, view.network, actions);
}

const fn explained(network: NetworkUse) -> &'static str {
    match network {
        NetworkUse::Off => "Fastest. An object that was covered may not be found again.",
        NetworkUse::WhenInDoubt => "The network helps only where the tracker is unsure.",
        NetworkUse::Regular => "The network checks the tracker every few frames.",
        NetworkUse::EveryFrame => "The most careful and the slowest.",
    }
}

/// Скачана ли сеть.
fn network(
    ui: &mut Ui,
    config: &AppConfig,
    network: &NetworkView,
    actions: &mut Vec<SettingsAction>,
) {
    let (text, button) = match network {
        NetworkView::Settled => return,
        NetworkView::Missing { bytes, failure, .. } => {
            let offer = || notices::tracking_model_offer(*bytes);
            let text = failure.clone().unwrap_or_else(offer);
            (text, ("Download", TrackRequest::FetchNetwork))
        }
        NetworkView::Downloading { done, total } => {
            let text = notices::downloaded_text(*done, *total);
            let stop = ("Stop download", TrackRequest::StopFetching);
            (format!("Downloading… {text}"), stop)
        }
    };
    let (label, request) = button;
    row(ui, config, "On this computer", |knob| {
        let ready = Availability::enabled();
        if labelled_button(knob, None, label, ButtonLook::Raised, ready, config).clicked() {
            actions.push(SettingsAction::Track(request));
        }
    });
    hint(ui, config, &text);
}
