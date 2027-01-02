//! Раздел инструмента: каким он звучит, что играет и его ручки.
use super::{
    knob_owner::KnobOwner,
    knobs::{self, KnobPanel},
    particles::note,
    rows::{
        Edits, RIGHT_MARGIN, TALL_ROW_HEIGHT, combo_row, label_column, section_header,
        segmented_row,
    },
    selection_view::InspectorSelection,
};
use crate::widgets::deed;
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        ids::ClipId,
        instrument::{Instrument, InstrumentKind},
        performance::{Hits, Performance, Plays, Repeats},
        project::{Clip, InstrumentEdit, PerformanceEdit},
        sound_nodes,
    },
    ui::{note_names::full_name, notices},
    widgets::{
        control::Availability,
        menu::menu_marked_row,
        name_field::{NameEdit, NameSpec, editable_name},
    },
};
use egui::{Align, Id, Layout, Ui, Vec2};

const NO_BODIES: &str =
    "Add physics to a clip first: the instrument will answer every hit it makes.";
const UNKNOWN: &str = "This instrument is not installed. Its notes and settings are kept.";
/// На сколько октав в обе стороны от середины предложить высоту удара.
const HIT_PITCHES: std::ops::RangeInclusive<i32> = 24..=96;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Notes,
    Hits,
}

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let Some(performance) = clip.performance() else {
        return;
    };
    let Some(instrument) = performance.found() else {
        return;
    };
    let _ = section_header(ui, config, "Instrument", None, availability);
    // Имя, вид и ручки — у самого инструмента, а что играть, у каждого клипа своё.
    let whom = protocol::ObjectId::Instrument(performance.instrument().value());
    deed::about(ui, [&whom], |ui| {
        deed::leading(ui, &["instrument.rename"], |ui| {
            name_row(ui, config, (performance, instrument), availability, edits)
        });
        kind_row(ui, config, (performance, instrument), availability, edits);
    });
    let Some(node) = instrument.node() else {
        note(ui, config, UNKNOWN);
        return;
    };
    if sound_nodes::wakes(node) == sound_nodes::Wakes::WhenPlayed {
        plays(
            ui,
            config,
            selection,
            (clip, performance),
            availability,
            edits,
        );
    }
    let panel = KnobPanel {
        config,
        owner: KnobOwner::Instrument {
            selection,
            clip,
            instrument,
        },
        availability,
        frame_aspect: selection.document().settings().frame_size().aspect_ratio(),
    };
    deed::about(ui, [&whom], |ui| knobs::show(ui, &panel, edits));
}

/// Имя инструмента: у копий клипа оно общее, как и сам инструмент.
fn name_row(
    ui: &mut Ui,
    config: &AppConfig,
    (performance, instrument): (&Performance, &Instrument),
    availability: Availability,
    edits: &mut Edits,
) {
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, "Name", config);
        let spec = NameSpec {
            id: Id::new(("instrument-name", performance.instrument())),
            name: &instrument.name,
            label: "Instrument name",
            width: (row.available_width() - RIGHT_MARGIN).max(0.0),
        };
        match editable_name(row, &spec, availability, config, |_| {}) {
            NameEdit::Renamed(name) => edits.commands.push(EditorCommand::EditInstrument {
                instrument: performance.instrument(),
                edit: InstrumentEdit::Rename(name),
            }),
            NameEdit::Overtaken => edits.notice = Some(notices::NAME_CHANGED_WHILE_TYPED),
            NameEdit::Kept => {}
        }
    });
}

/// Какой инструмент играет те же ноты.
fn kind_row(
    ui: &mut Ui,
    config: &AppConfig,
    (performance, instrument): (&Performance, &Instrument),
    availability: Availability,
    edits: &mut Edits,
) {
    let shown = instrument
        .node()
        .map_or(&*instrument.kind.name, |node| node.name());
    deed::leading(ui, &["instrument.set_sound"], |ui| {
        combo_row(ui, config, "Plays as", shown, availability, |menu| {
            for node in sound_nodes::offered_instruments() {
                let kind = InstrumentKind::ours(node.id().as_str());
                let is_own = kind == instrument.kind;
                if menu_marked_row(menu, node.name(), is_own, config).clicked() && !is_own {
                    edits.commands.push(EditorCommand::EditInstrument {
                        instrument: performance.instrument(),
                        edit: InstrumentEdit::BecomeKind(kind),
                    });
                }
            }
        })
    });
}

fn plays(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, performance): (&Clip, &Performance),
    availability: Availability,
    edits: &mut Edits,
) {
    let mut push = |edit| {
        let clip = clip.id();
        edits
            .commands
            .push(EditorCommand::EditPerformance { clip, edit });
    };
    let struck: Vec<&Clip> = struck_clips(selection);
    let own = match performance.plays() {
        Plays::Pattern { .. } => Source::Notes,
        Plays::Hits(_) => Source::Hits,
    };
    let choices = [(Source::Notes, "Notes"), (Source::Hits, "Hits of…")];
    let wanted = deed::leading(
        ui,
        &["instrument.play_hits", "instrument.play_notes"],
        |ui| segmented_row(ui, config, "Plays", &choices, own, availability),
    );
    match (own, wanted) {
        (Source::Hits, Source::Notes) => push(PerformanceEdit::PlayNotes),
        // Слушать начинают всех, кто ударяется: лишнего потом снимают в списке.
        (Source::Notes, Source::Hits) if !struck.is_empty() => {
            let all = struck.iter().map(|clip| clip.id()).collect();
            push(PerformanceEdit::PlayHits(Hits::of(all)));
        }
        _ => {}
    }
    match performance.plays() {
        Plays::Pattern { repeats, .. } => {
            let choices = [(Repeats::Once, "Once"), (Repeats::Round, "In a loop")];
            let wanted = deed::leading(ui, &["instrument.set_repeats"], |ui| {
                segmented_row(ui, config, "Notes go", &choices, *repeats, availability)
            });
            if wanted != *repeats {
                push(PerformanceEdit::SetRepeats(wanted));
            }
            if struck.is_empty() {
                note(ui, config, NO_BODIES);
            }
        }
        Plays::Hits(hits) => {
            let mut changed = None;
            struck_row(ui, config, (hits, &struck), availability, &mut changed);
            pitch_row(ui, config, selection, hits, availability, &mut changed);
            if let Some(changed) = changed {
                push(PerformanceEdit::PlayHits(changed));
            }
        }
    }
}

/// Клипы, которые могут обо что-то удариться.
fn struck_clips<'a>(selection: &InspectorSelection<'a>) -> Vec<&'a Clip> {
    let tracks = selection.document().tracks().iter();
    let clips = tracks.flat_map(|track| track.clips());
    clips.filter(|clip| clip.physics().is_some()).collect()
}

fn struck_row(
    ui: &mut Ui,
    config: &AppConfig,
    (hits, struck): (&Hits, &[&Clip]),
    availability: Availability,
    changed: &mut Option<Hits>,
) {
    let is_heard = |clip: ClipId| hits.of.contains(&clip);
    let heard: Vec<_> = struck.iter().filter(|clip| is_heard(clip.id())).collect();
    let shown = match heard.as_slice() {
        [] => "Choose a clip".to_owned(),
        [one] => one.title().to_owned(),
        many => format!("{} clips", many.len()),
    };
    deed::leading(ui, &["instrument.play_hits"], |ui| {
        combo_row(ui, config, "Hits of", &shown, availability, |menu| {
            for clip in struck {
                // Клипы с одинаковыми именами не должны нажиматься вместе.
                menu.push_id(clip.id(), |menu| {
                    let is_own = is_heard(clip.id());
                    if menu_marked_row(menu, clip.title(), is_own, config).clicked() {
                        let mut of = hits.of.clone();
                        if is_own {
                            of.retain(|known| *known != clip.id());
                        } else {
                            of.push(clip.id());
                        }
                        // Последний клип не снимают: слушать было бы некого, а для нот есть свой выбор.
                        *changed = (!of.is_empty()).then(|| Hits { of, ..hits.clone() });
                    }
                });
            }
        })
    });
}

/// На какой ноте отвечать. Предложены ноты лада проекта.
fn pitch_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    hits: &Hits,
    availability: Availability,
    changed: &mut Option<Hits>,
) {
    const USUAL: &str = "Its own";
    let key = selection.document().music().key;
    let shown = hits.pitch.map(|pitch| full_name(pitch.round() as i32));
    let shown = shown.as_deref().unwrap_or(USUAL);
    deed::leading(ui, &["instrument.play_hits"], |ui| {
        combo_row(ui, config, "Note", shown, availability, |menu| {
            let mut offer = |menu: &mut Ui, label: &str, pitch: Option<f32>| {
                let is_own = hits.pitch == pitch;
                if menu_marked_row(menu, label, is_own, config).clicked() && !is_own {
                    *changed = Some(Hits {
                        pitch,
                        ..hits.clone()
                    });
                }
            };
            offer(menu, USUAL, None);
            for pitch in HIT_PITCHES.filter(|pitch| key.holds(*pitch as f32)) {
                offer(menu, &full_name(pitch), Some(pitch as f32));
            }
        })
    });
}
