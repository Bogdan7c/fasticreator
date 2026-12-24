//! Как ведёт себя плеер.
use super::{
    SettingsAction, SettingsView,
    rows::{hint, switch},
};
use crate::{config::AppConfig, workspace::WorkspaceAction};
use egui::Ui;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let pauses = view.settings.pause_on_scrub();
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
}
