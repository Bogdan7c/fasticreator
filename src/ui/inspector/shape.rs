//! Раздел «Shape»: вид фигуры и её ручки.
use super::{
    knob_owner::KnobOwner,
    knobs::{self, KnobPanel},
    rows::{Edits, combo_row, section_header},
    selection_view::{InspectorSelection, pack_commands},
};
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        project::Clip,
        settings::FrameSize,
        shape::{ShapeEdit, ShapeKind},
    },
    widgets::{control::Availability, menu::menu_marked_row},
};
use egui::Ui;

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
    if section_header(
        ui,
        config,
        "Shape",
        Some("Reset the shape, but keep its size"),
        availability,
    ) {
        edits
            .commands
            .extend(for_all(selection, |_| Some(ShapeEdit::Reset)));
    }
    let mut chosen = None;
    combo_row(
        ui,
        config,
        "Kind",
        shape.kind().label(),
        availability,
        |menu| {
            for kind in ShapeKind::ALL {
                let is_current = kind == shape.kind();
                if menu_marked_row(menu, kind.label(), is_current, config).clicked() {
                    chosen = Some(kind);
                }
            }
        },
    );
    if let Some(kind) = chosen {
        let become_it = |clip: &Clip| {
            let is_other = clip.shape().is_some_and(|shape| shape.kind() != kind);
            is_other.then_some(ShapeEdit::Become(kind))
        };
        edits.commands.extend(for_all(selection, become_it));
    }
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
