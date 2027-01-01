//! Вид окна и сохранение проекта.
use super::{
    SettingsAction, SettingsView,
    rows::{hint, number, row, switch, wide},
};
use crate::widgets::deed;
use crate::{
    config::AppConfig,
    model::motion::MotionParameter,
    preferences::touched::Touched,
    theme::ThemeChoice,
    widgets::{
        control::Availability,
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        segmented::segmented,
    },
    workspace::{UiScale, VoiceSettings, WorkspaceAction, WorkspaceSettings},
};
use egui::{ComboBox, Ui};
use std::time::Duration;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let settings = view.settings;
    row(ui, config, "Theme", |knob| {
        wide(knob, 300.0, |knob| {
            let mut theme = settings.theme;
            let choices = ThemeChoice::ALL.map(|theme| (theme, theme.label()));
            segmented(knob, &choices, &mut theme, config);
            if theme != settings.theme {
                actions.push(SettingsAction::Workspace(WorkspaceAction::SetTheme(theme)));
            }
        });
    });
    row(ui, config, "Interface size", |knob| {
        let mut scale = settings.scale;
        ComboBox::from_id_salt("settings_scale")
            .selected_text(scale.label())
            .show_ui(knob, |menu| {
                for choice in UiScale::ALL {
                    menu.selectable_value(&mut scale, choice, choice.label());
                }
            });
        if scale != settings.scale {
            actions.push(SettingsAction::Workspace(WorkspaceAction::SetScale(scale)));
        }
    });
    if deed::leading(ui, deed::OWNER_ONLY, |ui| {
        switch(ui, config, "Autosave", settings.autosave)
    }) {
        actions.push(SettingsAction::ToggleAutosave);
    }
    if settings.autosave {
        deed::leading(ui, deed::OWNER_ONLY, |ui| {
            autosave_period(ui, config, settings, actions)
        });
    }
    hint(ui, config, "Starts after the project is saved once.");
    if switch(ui, config, "Keep music whole", settings.keep_music) {
        actions.push(SettingsAction::ToggleKeepMusic);
    }
    hint(
        ui,
        config,
        "Cutting words out of the text leaves the music under them playing on.",
    );
    deed::leading(ui, deed::OWNER_ONLY, |ui| {
        voice_countdown(ui, config, settings.voice, actions)
    });
    if switch(ui, config, "Round motion paths", settings.round_paths) {
        actions.push(SettingsAction::ToggleRoundPaths);
    }
    hint(
        ui,
        config,
        "A clip passes new points of its path in a curve. Off: it turns at a corner.",
    );
    if switch(ui, config, "Snap on the picture", settings.frame_snap.on) {
        actions.push(SettingsAction::ToggleFrameSnap);
    }
    hint(
        ui,
        config,
        "Clips stick to the edges and middles of the frame and of each other, and to equal gaps. \
         Hold Ctrl to do the opposite.",
    );
    motion_length(ui, config, settings.motion_seconds, actions);
}

fn autosave_period(
    ui: &mut Ui,
    config: &AppConfig,
    settings: &WorkspaceSettings,
    actions: &mut Vec<SettingsAction>,
) {
    const LABEL: &str = "Save every";
    row(ui, config, LABEL, |knob| {
        let limits = WorkspaceSettings::AUTOSAVE_SECONDS;
        let spec = NumberSpec::new("settings_autosave_period", LABEL)
            .range(f64::from(*limits.start())..=f64::from(*limits.end()))
            .decimals(0)
            .suffix(" s");
        let value = NumberValue::Single(settings.autosaving().every.as_secs_f64());
        let field = NumberField::new(spec, value, config);
        if let NumberEdit::Changed(seconds) = field.show(knob, Availability::enabled()).edit {
            let every = Duration::from_secs(seconds as u64);
            actions.push(SettingsAction::SetAutosavePeriod(every));
        }
    });
}

fn voice_countdown(
    ui: &mut Ui,
    config: &AppConfig,
    current: VoiceSettings,
    actions: &mut Vec<SettingsAction>,
) {
    const LABEL: &str = "Voice countdown";
    let mut wanted = current;
    row(ui, config, LABEL, |knob| {
        let limits = VoiceSettings::COUNTDOWN_SECONDS;
        let seconds = &mut wanted.countdown_seconds;
        number(knob, config, LABEL, " s", limits, seconds);
    });
    let touched = Touched::between(current, wanted);
    actions.extend(touched.map(SettingsAction::SetVoice));
    hint(
        ui,
        config,
        "Before a voice recording starts. 0: it starts as soon as the microphone is on.",
    );
}

/// Общая длина новых появлений и уходов. Выключена — у каждого движения длина своя.
fn motion_length(
    ui: &mut Ui,
    config: &AppConfig,
    seconds: Option<f32>,
    actions: &mut Vec<SettingsAction>,
) {
    let length = MotionParameter::Length.described();
    if switch(ui, config, "Same animation length", seconds.is_some()) {
        let usual = length.knob().default().number();
        let turned_on = usual.filter(|_| seconds.is_none());
        actions.push(SettingsAction::SetMotionSeconds(turned_on));
    }
    if let Some(seconds) = seconds {
        let limits = length.limits();
        let spec = NumberSpec::new("animation-length", "Animation length")
            .suffix("s")
            .range(f64::from(limits.least)..=f64::from(limits.most))
            .step(0.05)
            .decimals(2);
        let value = NumberValue::Single(f64::from(seconds));
        row(ui, config, "Animation length", |knob| {
            let field = NumberField::new(spec, value, config);
            if let NumberEdit::Changed(entered) = field.show(knob, Availability::enabled()).edit {
                actions.push(SettingsAction::SetMotionSeconds(Some(entered as f32)));
            }
        });
    }
    hint(
        ui,
        config,
        "For new In and Out animations. Off: each animation has a length of its own.",
    );
}
