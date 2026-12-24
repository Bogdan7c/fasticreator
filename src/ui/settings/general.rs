//! Вид окна и сохранение проекта.
use super::{
    SettingsAction, SettingsView,
    rows::{hint, row, switch, wide},
};
use crate::{
    config::AppConfig,
    theme::ThemeChoice,
    widgets::segmented::segmented,
    workspace::{UiScale, WorkspaceAction},
};
use egui::{ComboBox, Ui};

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
    if switch(ui, config, "Autosave", settings.autosave) {
        actions.push(SettingsAction::ToggleAutosave);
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
    if switch(ui, config, "Round motion paths", settings.round_paths) {
        actions.push(SettingsAction::ToggleRoundPaths);
    }
    hint(
        ui,
        config,
        "A clip passes new points of its path in a curve. Off: it turns at a corner.",
    );
}
