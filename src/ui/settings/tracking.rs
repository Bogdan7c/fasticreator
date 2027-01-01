//! Когда нейросеть помогает искать предметы.
use super::{
    SettingsAction, SettingsView,
    models::model_choice,
    rows::{hint, number, row, switch, wide},
};
use crate::preferences::touched::Touched;
use crate::widgets::deed::{self, LeadsTo as _};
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
    workspace::{DropPlace, HiddenFace, NetworkUse, TrackingSettings},
};
use egui::Ui;

const PLACES: [(DropPlace, &str); 3] = [
    (DropPlace::Dropped, "Where dropped"),
    (DropPlace::Above, "Above"),
    (DropPlace::Below, "Below"),
];
const PLACE_WIDTH: f32 = 300.0;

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
            let limits = TrackingSettings::EVERY_FRAMES;
            let spec = NumberSpec::new("settings_every_frames", "Look every")
                .range(f64::from(*limits.start())..=f64::from(*limits.end()))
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
        deed::leading(ui, deed::OWNER_ONLY, |ui| {
            model_choice(ui, config, label, known, chosen)
        });
    }
    network(ui, config, view.network, actions);
    dropping(ui, config, &mut wanted);
    let touched = Touched::between(current.clone(), wanted);
    actions.extend(touched.map(SettingsAction::SetTracking));
}

/// Бросок титров и клипов на картинку.
fn dropping(ui: &mut Ui, config: &AppConfig, wanted: &mut TrackingSettings) {
    row(ui, config, "Title on a face", |knob| {
        wide(knob, PLACE_WIDTH, |knob| {
            segmented(knob, &PLACES, &mut wanted.title_on_face, config);
        });
    });
    row(ui, config, "Title on an object", |knob| {
        wide(knob, PLACE_WIDTH, |knob| {
            segmented(knob, &PLACES, &mut wanted.title_on_object, config);
        });
    });
    row(ui, config, "Effect, face hidden", |knob| {
        wide(knob, PLACE_WIDTH, |knob| {
            // Порядок и слова те же, что у «When hidden» в инспекторе.
            let choices = [
                (HiddenFace::Fade, "Fade"),
                (HiddenFace::Wait, "Wait"),
                (HiddenFace::Keep, "Keep"),
            ];
            segmented(knob, &choices, &mut wanted.effect_on_hidden_face, config);
        });
    });
    row(ui, config, "Dropping picks", |knob| {
        wide(knob, PLACE_WIDTH, |knob| {
            let choices = [(false, "Objects"), (true, "Surfaces")];
            segmented(knob, &choices, &mut wanted.prefers_surfaces, config);
        });
    });
    hint(
        ui,
        config,
        "Drag a title, a clip or an effect from the library onto the picture. Hold Shift to pick the other kind, Alt to just place it.",
    );
    if switch(ui, config, "Skip background", wanted.skips_background) {
        wanted.skips_background = !wanted.skips_background;
    }
    hint(ui, config, "Walls and sky do not light up while you drag.");
    row(ui, config, "Face confidence", |knob| {
        let mut percent = u32::from(wanted.face_confidence);
        number(knob, config, "Face confidence", "%", 30..=99, &mut percent);
        wanted.face_confidence = percent.min(99) as u8;
    });
    hint(
        ui,
        config,
        "Lower finds more faces and more false ones. Faces: YuNet by Shiqi Yu, MIT.",
    );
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
            let fetch = ("Download", TrackRequest::FetchNetwork, "models.fetch");
            (text, fetch)
        }
        NetworkView::Downloading { done, total } => {
            let text = notices::downloaded_text(*done, *total);
            let stop = ("Stop download", TrackRequest::StopFetching, "job.cancel");
            (format!("Downloading… {text}"), stop)
        }
    };
    let (label, request, name) = button;
    row(ui, config, "On this computer", |knob| {
        let ready = Availability::enabled();
        if labelled_button(knob, None, label, ButtonLook::Raised, ready, config)
            .leads_to(&[name])
            .clicked()
        {
            actions.push(SettingsAction::Track(request));
        }
    });
    hint(ui, config, &text);
}
