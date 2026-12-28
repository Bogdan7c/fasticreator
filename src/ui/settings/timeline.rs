//! Как ведёт себя таймлайн под рукой.
use super::{
    SettingsAction, SettingsView,
    rows::{hint, row},
};
use crate::preferences::touched::Touched;
use crate::{
    config::AppConfig,
    widgets::{
        control::Availability,
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
    },
    workspace::{OccupiedChoice, OccupiedSettings},
};
use egui::{ComboBox, Ui};

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let current = view.settings.occupied;
    let mut wanted = current;
    row(ui, config, "Clip dropped on another", |knob| {
        ComboBox::from_id_salt("settings_occupied")
            .width(200.0)
            .selected_text(wanted.clip.label())
            .show_ui(knob, |menu| {
                for choice in OccupiedChoice::ALL {
                    menu.selectable_value(&mut wanted.clip, choice, choice.label());
                }
            });
    });
    let explained = match wanted.clip {
        OccupiedChoice::FreeTrack => {
            "Nothing gets hidden: the clip takes the nearest free track, or a new one."
        }
        OccupiedChoice::Replace => {
            "The clip stays where you drop it and cuts away what was under it. The main track \
             still makes room while its magnet is on."
        }
    };
    hint(ui, config, explained);
    // Затирающий клип к соседу не прижимается: ручка без дела только сбивала бы с толку.
    if wanted.clip == OccupiedChoice::FreeTrack {
        press(ui, config, &mut wanted);
    }
    let touched = Touched::between(current, wanted);
    actions.extend(touched.map(SettingsAction::SetOccupied));
}

fn press(ui: &mut Ui, config: &AppConfig, wanted: &mut OccupiedSettings) {
    const LABEL: &str = "Press against a neighbor";
    row(ui, config, LABEL, |knob| {
        let limits = OccupiedSettings::PRESSES;
        let spec = NumberSpec::new("settings_press_within", LABEL)
            .range(f64::from(*limits.start())..=f64::from(*limits.end()))
            .suffix(" px")
            .width(64.0);
        let value = NumberValue::Single(f64::from(wanted.press_within()));
        let field = NumberField::new(spec, value, config);
        if let NumberEdit::Changed(entered) = field.show(knob, Availability::enabled()).edit {
            wanted.press_within = entered as f32;
        }
    });
    hint(
        ui,
        config,
        "A clip that overlaps its neighbor by less than this stays on its track, edge to edge. 0: never.",
    );
}
