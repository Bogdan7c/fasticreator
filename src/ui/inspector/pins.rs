//! Раздел «Pins»: булавки клипа и ручки выбранной.
use super::{
    PinRequest,
    creative::small_button,
    knob_owner::KnobOwner,
    knobs::{self, KnobPanel, RARE},
    rows::{Edits, HeaderButton, NumberChip, TALL_ROW_HEIGHT, number_chips, section_header_with},
    selection_view::InspectorSelection,
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::{EditorCommand, PinEdit},
    model::{
        pins::{PinKnob, PinNumber, Pins},
        project::Clip,
    },
    state::{last_choice::LastChoice, pin_tool::PinTool},
    widgets::{control::Availability, icons::IconKind},
};
use egui::{Align, Button, Layout, RichText, Ui, Vec2};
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
    let button = deed::leading(ui, deed::STAYS_HERE, |ui| {
        section_header_with(ui, config, "Pins", Some(button), availability)
    });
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
        let shown = (pin, pins.pin_name(pin));
        let owner = clip.id();
        edits.in_sight.push(LastChoice::Pin { clip: owner, pin });
        let whom = protocol::ObjectId::Pin {
            clip: owner.value(),
            pin: pin.value(),
        };
        deed::about(ui, [whom], |ui| {
            pin_header(ui, config, clip, shown, availability, edits)
        });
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
    if ui
        .add_enabled(availability.is_enabled(), remove)
        .leads_to(&["pin.clear"])
        .clicked()
    {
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
    let known: Vec<PinNumber> = pins.numbers().collect();
    let chips = known.iter().map(|pin| NumberChip {
        number: pins.pin_label(*pin),
        name: pins.pin_name(*pin),
        is_chosen: chosen == Some(*pin),
    });
    if let Some(place) = number_chips(ui, chips) {
        let pin = known[place];
        edits.pins = Some(PinRequest::Choose {
            clip: clip.id(),
            pin: (chosen != Some(pin)).then_some(pin),
        });
    }
}

fn pin_header(
    ui: &mut Ui,
    config: &AppConfig,
    clip: &Clip,
    (pin, name): (PinNumber, String),
    availability: Availability,
    edits: &mut Edits,
) {
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        row.label(RichText::new(name).color(config.theme.text_primary));
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            if deed::leading(end, &["pin.remove"], |end| {
                small_button(end, IconKind::Trash, "Remove pin", availability, config)
            }) {
                edits.commands.push(EditorCommand::EditPins {
                    clip: clip.id(),
                    edit: PinEdit::Remove(pin),
                });
            }
        });
    });
}
