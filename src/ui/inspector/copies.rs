//! Раздел «Copies»: клип, повторённый много раз.
use super::{
    knob_owner::{CopiesPart, KnobOwner},
    knobs::{self, KnobPanel},
    rows::{Edits, HeaderButton, combo_row, section_header_with},
    selection_view::{InspectorSelection, pack_commands},
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::{CopiesEdit, EditorCommand},
    engine::one_copy_area,
    model::{
        copies::{Copies, CopiesArrange, CopiesKnob},
        mask::MaskVector,
        project::Clip,
    },
    widgets::{control::Availability, icons::IconKind, menu::menu_marked_row},
};
use egui::{Label, RichText, Ui};
use property::KnobValue;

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
    let button = deed::leading(ui, &["copies.add", "copies.remove"], |ui| {
        section_header_with(ui, config, "Copies", Some(button), availability)
    });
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
    let show_part = |ui: &mut Ui, part, edits: &mut Edits| {
        let panel = KnobPanel {
            config,
            owner: KnobOwner::Copies {
                selection,
                clip,
                copies,
                part,
            },
            availability,
            frame_aspect: frame.aspect_ratio(),
        };
        knobs::show(ui, &panel, edits);
    };
    let known = edits.commands.len();
    show_part(ui, CopiesPart::Arrange, edits);
    choose_first_guide(selection, clip, copies, known, edits);
    let at = clip.local_time(selection.playhead());
    if copies.arrange_at(at).needs_guide() {
        guide_row(ui, config, selection, (clip, copies), availability, edits);
    }
    show_part(ui, CopiesPart::Rest, edits);
}

const NO_GUIDE: &str = "Draw a line or a shape, and the copies will follow it";
const NOTE_SIZE: f32 = 11.0;

/// Человек только что попросил поставить копии по фигуре: той же правкой стена ложится на прежнюю, а если её
/// ещё не выбирали — на ближайшую. Сама собой фигура не меняется никогда.
fn choose_first_guide(
    selection: &InspectorSelection<'_>,
    clip: &Clip,
    copies: &Copies,
    known: usize,
    edits: &mut Edits,
) {
    let at = clip.local_time(selection.playhead());
    let already_follows = copies.arrange_at(at).needs_guide() && !copies.guide().is_empty();
    if edits.commands.len() == known || already_follows {
        return;
    }
    let arrange = CopiesKnob::Arrange.id();
    let asks = |command: &EditorCommand| {
        matches!(command, EditorCommand::EditCopies { edit: CopiesEdit::Values(values), .. }
            if matches!(values.get(&arrange), Some(KnobValue::Choice(id))
                if CopiesArrange::named(*id).needs_guide()))
    };
    if !edits.commands[known..].iter().any(asks) {
        return;
    }
    let offered = selection.document().guides_for(clip.id());
    let nearest = offered.first().map(|shape| shape.id());
    let Some(guide) = copies.guide().first().copied().or(nearest) else {
        return;
    };
    let mut parts = edits.commands.split_off(known);
    parts.push(EditorCommand::EditCopies {
        clip: clip.id(),
        edit: CopiesEdit::Guide(guide),
    });
    edits.commands.extend(pack_commands(parts));
}

/// Какой фигуре следуют копии.
fn guide_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, copies): (&Clip, &Copies),
    availability: Availability,
    edits: &mut Edits,
) {
    let document = selection.document();
    let offered = document.guides_for(clip.id());
    let is_own = |shape: &Clip| copies.guide().contains(&shape.id());
    let mut pieces = copies.guide().iter();
    let current = pieces.find_map(|piece| document.clip(*piece));
    if offered.is_empty() && current.is_none() {
        let note = RichText::new(NO_GUIDE).color(config.theme.text_secondary);
        ui.add(Label::new(note.size(NOTE_SIZE)).wrap());
        return;
    }
    let shown = current.map_or("Choose a shape", Clip::title);
    deed::leading(ui, &["copies.set_guide"], |ui| {
        combo_row(ui, config, "Shape", shown, availability, |menu| {
            for shape in offered {
                // Фигуры с одинаковыми именами не должны нажиматься вместе.
                menu.push_id(shape.id(), |menu| {
                    let row = menu_marked_row(menu, shape.title(), is_own(shape), config);
                    let row = row.about([protocol::ObjectId::Clip(shape.id().value())]);
                    if row.clicked() && !is_own(shape) {
                        edits.commands.push(EditorCommand::EditCopies {
                            clip: clip.id(),
                            edit: CopiesEdit::Guide(shape.id()),
                        });
                    }
                });
            }
        })
    });
}

/// Копии, которые сразу помещаются в кадр: дальше их правят, а не ищут за его краем.
fn first_copies(selection: &InspectorSelection<'_>, clip: &Clip) -> Copies {
    let (document, at) = (selection.document(), selection.playhead());
    let Some(area) = one_copy_area(document, clip, at, selection.knowledge()) else {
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
