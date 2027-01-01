//! Раздел «Shape»: вид фигуры и её ручки.
use super::{
    family,
    knob_owner::KnobOwner,
    knobs::{self, KnobPanel},
    rows::{Edits, combo_row, section_header, segmented_row},
    selection_view::{InspectorSelection, pack_commands},
};
use crate::widgets::deed;
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        project::Clip,
        settings::FrameSize,
        shape::{Shape, ShapeBuild, ShapeEdit, ShapeKnob},
    },
    widgets::{control::Availability, menu::menu_marked_row},
};
use effect_catalog::KnobValues;
use egui::Ui;
use property::{KnobKind, KnobValue};

/// Показывается, когда выделены одни фигуры. Видны ручки первой, правка достаётся всем.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    frame: FrameSize,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.clips().next() else {
        return;
    };
    let Some(shape) = clip.shape() else {
        return;
    };
    if !selection.clips().all(|clip| clip.shape().is_some()) {
        return;
    }
    let is_reset = deed::leading(ui, &["shape.reset"], |ui| {
        let label = "Reset the shape, but keep its size";
        section_header(ui, config, "Shape", Some(label), availability)
    });
    if is_reset {
        edits
            .commands
            .extend(for_all(selection, |_| Some(ShapeEdit::Reset)));
    }
    let mut chosen = None;
    // У линии ключей на виде нет: линия и стрелка разнятся только концами. Остальным вид выбирают обычной
    // ручкой, а рисунку из файла выбирать не из чего.
    if shape.kind().build() == ShapeBuild::Line {
        deed::leading(ui, &["shape.become"], |ui| {
            combo_row(
                ui,
                config,
                "Kind",
                shape.kind().label(),
                availability,
                |menu| {
                    for kind in shape.kind().relatives() {
                        let is_current = kind == shape.kind();
                        if menu_marked_row(menu, kind.label(), is_current, config).clicked() {
                            chosen = Some(kind);
                        }
                    }
                },
            )
        });
    }
    if let Some(kind) = chosen {
        let become_it = |clip: &Clip| {
            let is_other = clip.shape().is_some_and(|shape| shape.kind() != kind);
            is_other.then_some(ShapeEdit::Become(kind))
        };
        edits.commands.extend(for_all(selection, become_it));
    }
    if shape.kind().build() == ShapeBuild::Line {
        deed::leading(ui, &["shape.set"], |ui| {
            ends_row(ui, config, selection, shape, availability, edits)
        });
    }
    family::size_row(ui, config, selection, shape, availability, edits);
    let owner = KnobOwner::Shape {
        selection,
        clip,
        shape,
    };
    let panel = KnobPanel {
        config,
        owner,
        availability,
        frame_aspect: frame.aspect_ratio(),
    };
    knobs::show(ui, &panel, edits);
}

/// Готовые пары концов: их хватает почти всегда, остальные лежат в «More».
const ENDS: [([&str; 2], &str); 4] = [
    (["none", "none"], "—"),
    (["none", "arrow"], "→"),
    (["arrow", "arrow"], "↔"),
    (["dot", "arrow"], "•→"),
];

fn ends_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    shape: &Shape,
    availability: Availability,
    edits: &mut Edits,
) {
    const TIPS: [ShapeKnob; 2] = [ShapeKnob::TipStart, ShapeKnob::TipEnd];
    let current = TIPS.map(|knob| shape.constant(knob.id()));
    let current = ENDS.iter().position(|(tips, _)| {
        let mut pairs = tips.iter().zip(&current);
        pairs.all(
            |(tip, now)| matches!(now, Some(KnobValue::Choice(chosen)) if chosen.as_str() == *tip),
        )
    });
    let choices = ENDS.iter().enumerate();
    let choices: Vec<_> = choices
        .map(|(index, (_, sign))| (Some(index), *sign))
        .collect();
    let wanted = deed::leading(ui, &["shape.set"], |ui| {
        segmented_row(ui, config, "Ends", &choices, current, availability)
    });
    let Some((tips, _)) = wanted
        .filter(|_| wanted != current)
        .and_then(|one| ENDS.get(one))
    else {
        return;
    };
    let values = TIPS.iter().zip(tips).filter_map(|(knob, tip)| {
        let KnobKind::Choice(choice) = shape.knob(knob.id())?.kind() else {
            return None;
        };
        let tip = choice
            .options()
            .iter()
            .find(|one| one.id.as_str() == *tip)?;
        Some((knob.id(), KnobValue::Choice(tip.id)))
    });
    let values: KnobValues = values.collect();
    let set = |clip: &Clip| {
        let is_line = clip
            .shape()
            .is_some_and(|shape| shape.kind().build() == ShapeBuild::Line);
        is_line.then(|| ShapeEdit::Values(values.clone()))
    };
    edits.commands.extend(for_all(selection, set));
}

/// Одна команда на все выделенные фигуры.
fn for_all(
    selection: &InspectorSelection<'_>,
    edit: impl Fn(&Clip) -> Option<ShapeEdit>,
) -> Option<EditorCommand> {
    let commands = selection.clips().filter_map(|clip| {
        Some(EditorCommand::EditClipShape {
            clip: clip.id(),
            edit: edit(clip)?,
        })
    });
    pack_commands(commands.collect())
}
