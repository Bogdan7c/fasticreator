//! Раздел «Zones»: места на картинке, где копии выглядят иначе.
use super::{
    creative::small_button,
    knob_owner::KnobOwner,
    knobs::{self, KnobPanel, RARE},
    rows::{Edits, HeaderButton, NumberChip, TALL_ROW_HEIGHT, number_chips, section_header_with},
    selection_view::InspectorSelection,
};
use crate::widgets::deed;
use crate::{
    config::AppConfig,
    editor::{CopiesEdit, EditorCommand},
    engine::{heart_of_wall, visible_area},
    model::{
        copies::{Copies, ZoneKnob, ZoneNumber},
        mask::MaskVector,
        project::Clip,
    },
    state::{last_choice::LastChoice, zone_desk::ZoneDesk},
    widgets::{control::Availability, icons::IconKind},
};
use egui::{Align, Layout, RichText, Ui, Vec2};
use property::Knob;

/// Какую часть короткой стороны стены занимает радиус новой зоны: видно и зону, и копии вокруг неё.
const FIRST_REACH: f32 = 0.4;
/// Радиус зоны, пока у клипа нет картинки.
const BLIND_REACH: f32 = 300.0;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    desk: &ZoneDesk,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let Some(copies) = clip.copies() else {
        return;
    };
    let button = HeaderButton {
        icon: IconKind::Plus,
        label: "Add zone",
    };
    let button = deed::leading(ui, &["copies.add_zone"], |ui| {
        section_header_with(ui, config, "Zones", Some(button), availability)
    });
    if button.is_some_and(|button| button.clicked()) {
        edits.commands.push(first_zone(selection, clip));
    }
    let Some(open) = desk.open_of(clip) else {
        return;
    };
    edits.in_sight.push(LastChoice::Zone {
        clip: clip.id(),
        zone: open,
    });
    let zones: Vec<ZoneNumber> = copies.zones().collect();
    if zones.len() > 1 {
        let chips = zones.iter().map(|zone| NumberChip {
            number: copies.zone_label(*zone),
            name: copies.zone_name(*zone),
            is_chosen: *zone == open,
        });
        if let Some(place) = number_chips(ui, chips) {
            edits.zone = Some((clip.id(), zones[place]));
        }
    }
    let named = (open, copies.zone_name(open));
    let whom = protocol::ObjectId::Zone {
        clip: clip.id().value(),
        zone: open.value(),
    };
    deed::about(ui, [whom], |ui| {
        zone_header(ui, config, clip, named, availability, edits)
    });
    let knobs = knobs_of(selection, clip, copies, open);
    let frame = selection.document().settings().frame_size();
    let panel = KnobPanel {
        config,
        owner: KnobOwner::Zone {
            selection,
            clip,
            knobs: &knobs,
        },
        availability,
        frame_aspect: frame.aspect_ratio(),
    };
    knobs::show(ui, &panel, edits);
}

/// Ручки открытой зоны: на виду то, что крутят все.
fn knobs_of(
    selection: &InspectorSelection<'_>,
    clip: &Clip,
    copies: &Copies,
    zone: ZoneNumber,
) -> Vec<Knob> {
    let is_rare = |knob: &Knob| {
        let rare = [ZoneKnob::Outside, ZoneKnob::Shift, ZoneKnob::Opacity];
        rare.iter().any(|rare| rare.id(zone) == knob.id())
    };
    let shown = copies.zone_knobs(zone, clip.local_time(selection.playhead()));
    shown
        .into_iter()
        .map(|knob| {
            if is_rare(&knob) {
                knob.in_group(RARE)
            } else {
                knob
            }
        })
        .collect()
}

/// Новая зона ложится туда, где есть копии: что она делает, видно сразу.
fn first_zone(selection: &InspectorSelection<'_>, clip: &Clip) -> EditorCommand {
    let (document, at) = (selection.document(), selection.playhead());
    let place =
        heart_of_wall(document, clip, at, selection.knowledge()).unwrap_or(MaskVector::ZERO);
    let area = visible_area(document, clip, at, selection.knowledge());
    let radius = area.map_or(BLIND_REACH, |area| {
        area.size.x.min(area.size.y) * FIRST_REACH
    });
    EditorCommand::EditCopies {
        clip: clip.id(),
        edit: CopiesEdit::AddZone { place, radius },
    }
}

fn zone_header(
    ui: &mut Ui,
    config: &AppConfig,
    clip: &Clip,
    (zone, name): (ZoneNumber, String),
    availability: Availability,
    edits: &mut Edits,
) {
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        row.label(RichText::new(name).color(config.theme.text_primary));
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            if deed::leading(end, &["copies.remove_zone"], |end| {
                small_button(end, IconKind::Trash, "Remove zone", availability, config)
            }) {
                edits.commands.push(EditorCommand::EditCopies {
                    clip: clip.id(),
                    edit: CopiesEdit::RemoveZone(zone),
                });
            }
        });
    });
}
