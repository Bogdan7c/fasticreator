//! Раздел «Copies»: клип, повторённый много раз.
use super::{
    knob_owner::KnobOwner,
    knobs::{self, KnobPanel},
    rows::{Edits, HeaderButton, section_header_with},
    selection_view::InspectorSelection,
};
use crate::{
    config::AppConfig,
    editor::{CopiesEdit, EditorCommand},
    engine::one_copy_area,
    model::{copies::Copies, mask::MaskVector, project::Clip},
    widgets::{control::Availability, icons::IconKind},
};
use egui::Ui;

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
    if !clip.can_be_copied() {
        return;
    }
    let button = match clip.copies() {
        None => HeaderButton {
            icon: IconKind::Plus,
            label: "Add copies",
        },
        Some(_) => HeaderButton {
            icon: IconKind::Close,
            label: "Remove copies",
        },
    };
    let button = section_header_with(ui, config, "Copies", Some(button), availability);
    if button.is_some_and(|button| button.clicked()) {
        let edit = match clip.copies() {
            None => CopiesEdit::Add(Box::new(first_copies(selection, clip))),
            Some(_) => CopiesEdit::Remove,
        };
        let clip = clip.id();
        edits
            .commands
            .push(EditorCommand::EditCopies { clip, edit });
    }
    let Some(copies) = clip.copies() else {
        return;
    };
    let frame = selection.document().settings().frame_size();
    let panel = KnobPanel {
        config,
        owner: KnobOwner::Copies {
            selection,
            clip,
            copies,
        },
        availability,
        frame_aspect: frame.aspect_ratio(),
    };
    knobs::show(ui, &panel, edits);
}

/// Копии, которые сразу помещаются в кадр: дальше их правят, а не ищут за его краем.
fn first_copies(selection: &InspectorSelection<'_>, clip: &Clip) -> Copies {
    let (document, at) = (selection.document(), selection.playhead());
    let Some(area) = one_copy_area(document, clip, at) else {
        return Copies::default();
    };
    let frame = document.settings().frame_size();
    let style = clip.evaluated_style_at(at);
    // Промежутки растут вместе с клипом, поэтому и кадр меряют его точками.
    // Масштаб — в процентах; у клипа, сжатого в точку, кадр был бы бесконечным.
    let own = |side: u32, percent: f32| side as f32 * 100.0 / percent.max(1.0);
    let frame = MaskVector::new(
        own(frame.width(), style.scale_x()),
        own(frame.height(), style.scale_y()),
    );
    Copies::fitting(area.size, frame)
}
