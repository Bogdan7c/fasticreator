//! Как вырезать предметы.
use super::{
    SettingsAction, SettingsView,
    rows::{hint, row, wide},
};
use crate::preferences::touched::Touched;
use crate::{
    config::AppConfig,
    widgets::{
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        segmented::segmented,
    },
    workspace::{CutoutOrder, ObjectMaskSettings},
};
use egui::Ui;

/// Размеры, которые выбирают чаще всего; любой другой набирают рядом.
const EDGE_SIZES: [(u32, &str); 4] = [
    (720, "720p"),
    (1080, "1080p"),
    (1440, "1440p"),
    (2160, "2160p"),
];

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let current = &view.settings.object_masks;
    let mut wanted: ObjectMaskSettings = current.clone();
    let ready = Availability::enabled();
    row(ui, config, "Start after picking", |knob| {
        let state = Selection::of(wanted.start_at_once);
        if toggle_switch_with(knob, state, "Start after picking", ready, config).clicked() {
            wanted.start_at_once = !wanted.start_at_once;
        }
    });
    hint(
        ui,
        config,
        if wanted.start_at_once {
            "The whole clip is cut out as soon as you pick an object."
        } else {
            "The mask waits for the “Cut out” button in the inspector."
        },
    );
    row(ui, config, "Order", |knob| {
        wide(knob, 260.0, |knob| {
            let choices = [
                (CutoutOrder::Finished, "Finished frames"),
                (CutoutOrder::ShapeFirst, "Shape first"),
            ];
            segmented(knob, &choices, &mut wanted.order, config);
        });
    });
    hint(
        ui,
        config,
        match wanted.order {
            CutoutOrder::Finished => "Every frame comes out complete, starting at the playhead.",
            CutoutOrder::ShapeFirst => {
                "A rough shape for the whole clip comes first, then the edge is refined."
            }
        },
    );
    row(ui, config, "Edge detail", |knob| {
        wide(knob, 300.0, |knob| {
            segmented(knob, &EDGE_SIZES, &mut wanted.edge_size, config);
        });
        let limits = ObjectMaskSettings::EDGE_SIZES;
        let spec = NumberSpec::new("settings_edge_size", "Edge detail")
            .range(f64::from(*limits.start())..=f64::from(*limits.end()))
            .suffix(" px")
            .width(84.0);
        let value = NumberValue::Single(f64::from(wanted.edge_size));
        let field = NumberField::new(spec, value, config);
        if let NumberEdit::Changed(size) = field.show(knob, ready).edit {
            // Поле уже держит число в своих границах.
            wanted.edge_size = size as u32;
        }
    });
    hint(
        ui,
        config,
        "Finer detail keeps more hair and takes longer. Existing masks are refined again.",
    );
    let touched = Touched::between(current.clone(), wanted);
    actions.extend(touched.map(SettingsAction::SetObjectMasks));
}
