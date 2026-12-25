//! Раздел «Pins»: булавки клипа и ручки выбранной.
use super::{
    PinRequest,
    creative::small_button,
    knob_owner::KnobOwner,
    knobs::{self, KnobPanel, RARE},
    rows::{Edits, HeaderButton, TALL_ROW_HEIGHT, section_header_with},
    selection_view::InspectorSelection,
};
use crate::{
    config::AppConfig,
    editor::{EditorCommand, PinEdit},
    model::{
        pins::{PinKnob, PinNumber, Pins},
        project::Clip,
    },
    state::pin_tool::PinTool,
    widgets::{control::Availability, icons::IconKind},
};
use egui::{Align, Button, Layout, RichText, Ui, Vec2, WidgetInfo, WidgetType};
use property::Knob;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    tool: &PinTool,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let Some(pins) = clip.pins() else {
        return;
    };
    let button = HeaderButton {
        icon: IconKind::Plus,
        label: "Add pins",
    };
    let button = section_header_with(ui, config, "Pins", Some(button), availability);
    let is_open = tool.clip() == Some(clip.id());
    if button.is_some_and(|button| button.clicked()) {
        edits.pins = Some(PinRequest::Open(clip.id()));
    }
    if pins.is_empty() {
        return;
    }
    let chosen = tool.chosen().filter(|_| is_open);
    numbers(ui, clip, pins, chosen, edits);
    if let Some(pin) = chosen.filter(|chosen| pins.numbers().any(|pin| pin == *chosen)) {
        pin_header(ui, config, clip, pin, availability, edits);
        let knobs = PinKnob::of(pin).map(|knob| named(knob, knob.knob().name()));
        rows(ui, config, selection, clip, &knobs, availability, edits);
        ui.add_space(6.0);
    }
    let common = common_knobs(pins);
    if common.is_empty() {
        return;
    }
    rows(ui, config, selection, clip, &common, availability, edits);
    let remove = Button::new("Remove all pins");
    if ui.add_enabled(availability.is_enabled(), remove).clicked() {
        edits.commands.push(EditorCommand::EditPins {
            clip: clip.id(),
            edit: PinEdit::Clear,
        });
    }
}

/// Описание ручки под её собственным именем: у каждой булавки оно своё.
fn named(knob: PinKnob, name: &str) -> Knob {
    knob.knob().clone().called(knob.id(), name)
}

/// Ручки, общие на все булавки. Одной гнуть нечего, и жёсткость ей ни к чему.
fn common_knobs(pins: &Pins) -> Vec<Knob> {
    if pins.numbers().count() < 2 {
        return Vec::new();
    }
    let knobs = PinKnob::COMMON.map(|knob| {
        let described = knob.knob().clone();
        match knob {
            PinKnob::Mesh => described.in_group(RARE),
            _ => described,
        }
    });
    knobs.into()
}

fn rows(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    clip: &Clip,
    knobs: &[Knob],
    availability: Availability,
    edits: &mut Edits,
) {
    let frame = selection.document().settings().frame_size();
    let panel = KnobPanel {
        config,
        owner: KnobOwner::Pins {
            selection,
            clip,
            knobs,
        },
        availability,
        frame_aspect: frame.aspect_ratio(),
    };
    knobs::show(ui, &panel, edits);
}

/// Булавки номерами в ряд: на фигуру их уходит десяток, и список занял бы всю панель.
fn numbers(ui: &mut Ui, clip: &Clip, pins: &Pins, chosen: Option<PinNumber>, edits: &mut Edits) {
    ui.horizontal_wrapped(|row| {
        for pin in pins.numbers() {
            let is_chosen = chosen == Some(pin);
            let label = pin.value().to_string();
            let response = row.selectable_label(is_chosen, label);
            let response = response.on_hover_text("Show it on the picture");
            let name = pin_name(pin);
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::SelectableLabel, true, is_chosen, &name)
            });
            if response.clicked() {
                edits.pins = Some(PinRequest::Choose {
                    clip: clip.id(),
                    pin: (!is_chosen).then_some(pin),
                });
            }
        }
    });
}

fn pin_name(pin: PinNumber) -> String {
    format!("Pin {}", pin.value())
}

fn pin_header(
    ui: &mut Ui,
    config: &AppConfig,
    clip: &Clip,
    pin: PinNumber,
    availability: Availability,
    edits: &mut Edits,
) {
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        row.label(RichText::new(pin_name(pin)).color(config.theme.text_primary));
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            if small_button(end, IconKind::Trash, "Remove pin", availability, config) {
                edits.commands.push(EditorCommand::EditPins {
                    clip: clip.id(),
                    edit: PinEdit::Remove(pin),
                });
            }
        });
    });
}
