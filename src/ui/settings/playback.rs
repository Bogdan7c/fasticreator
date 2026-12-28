//! Как ведёт себя плеер.
use super::{
    SettingsAction, SettingsView,
    rows::{hint, row, switch},
};
use crate::preferences::touched::Touched;
use crate::{
    config::AppConfig,
    theme::fonts,
    widgets::{
        control::Availability,
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
    },
    workspace::{OriginalsSettings, WorkspaceAction},
};
use egui::Ui;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let pauses = view.settings.pause_on_scrub;
    if switch(ui, config, "Pause while scrubbing", pauses) {
        let pause = WorkspaceAction::SetPauseOnScrub(!pauses);
        actions.push(SettingsAction::Workspace(pause));
    }
    hint(
        ui,
        config,
        "Playback stops when the playhead is dragged by hand.",
    );
    let previews = view.settings.hover_previews;
    if switch(ui, config, "Preview effects on hover", previews) {
        actions.push(SettingsAction::ToggleHoverPreviews);
    }
    hint(
        ui,
        config,
        "The player shows an effect while the mouse rests on its tile.",
    );
    let picking = view.settings.picture_picking;
    if switch(ui, config, "Select clips on the picture", picking) {
        actions.push(SettingsAction::TogglePicturePicking);
    }
    hint(
        ui,
        config,
        "A click in the player selects the clip under the mouse. Alt takes the one below, a double click goes inside a group.",
    );
    originals(ui, config, view.settings.originals, actions);
}

/// Кнопка Original: что она берёт и как показывает.
fn originals(
    ui: &mut Ui,
    config: &AppConfig,
    current: OriginalsSettings,
    actions: &mut Vec<SettingsAction>,
) {
    let mut wanted = current;
    ui.add_space(4.0);
    ui.label(fonts::strong("Original", 13.5, config.theme.text_primary));
    ui.colored_label(
        config.theme.text_secondary,
        "Shows the range or the selected clip as export will render it.",
    );
    ui.add_space(4.0);
    const LABEL: &str = "Without a selection";
    row(ui, config, LABEL, |knob| {
        let seconds = OriginalsSettings::SECONDS;
        let spec = NumberSpec::new("settings_originals_length", LABEL)
            .range(f64::from(*seconds.start())..=f64::from(*seconds.end()))
            .suffix(" s")
            .width(56.0);
        let value = NumberValue::Single(f64::from(wanted.seconds));
        let field = NumberField::new(spec, value, config);
        if let NumberEdit::Changed(length) = field.show(knob, Availability::enabled()).edit {
            wanted.seconds = length as u32;
        }
        knob.colored_label(config.theme.text_secondary, "around the playhead");
    });
    if switch(ui, config, "Play when ready", wanted.play_when_ready) {
        wanted.play_when_ready = !wanted.play_when_ready;
    }
    if switch(ui, config, "Repeat", wanted.repeat) {
        wanted.repeat = !wanted.repeat;
    }
    let touched = Touched::between(current, wanted);
    actions.extend(touched.map(SettingsAction::SetOriginals));
}
