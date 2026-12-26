//! Вода, песок и снег в инспекторе: что это, откуда берётся и с кем сталкивается.
use super::{
    knob_owner::PhysicsPart,
    particles::note,
    physics::{meeting_rows, show_knobs},
    rows::{Edits, combo_row, section_header},
    selection_view::InspectorSelection,
};
use crate::{
    config::AppConfig,
    editor::{EditorCommand, PhysicsEdit},
    model::{
        ids::ClipId,
        physics::{ComesFrom, MatterKind, Physics, PhysicsKnob},
        project::Clip,
    },
    widgets::{control::Availability, menu::menu_marked_row},
};
use effect_catalog::KnobValues;
use egui::Ui;
use property::{KnobKind, KnobValue};

const NOTHING: &str = "Nothing";

/// Раздел вещества. Другим клипам он не нужен.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    if !selection.clips().all(Clip::is_matter) {
        return;
    }
    let mut clips = selection.clips();
    let own = clips.find_map(|clip| {
        let physics = clip.physics()?;
        Some((clip, physics, physics.matter()?))
    });
    let Some((clip, physics, kind)) = own else {
        return;
    };
    let _ = section_header(ui, config, "Matter", None, availability);
    kind_row(ui, config, selection, kind, availability, edits);
    if selection.single_clip().is_some() {
        source_rows(ui, config, selection, (clip, physics), availability, edits);
    }
    let body = PhysicsPart::Body;
    show_knobs(
        ui,
        config,
        selection,
        (clip, physics, body),
        availability,
        edits,
    );
    meeting_rows(ui, config, selection, (clip, physics), availability, edits);
    ui.add_space(6.0);
}

fn edit(clip: ClipId, edit: PhysicsEdit) -> EditorCommand {
    EditorCommand::EditPhysics { clip, edit }
}

fn kind_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    kind: MatterKind,
    availability: Availability,
    edits: &mut Edits,
) {
    combo_row(ui, config, "Kind", kind.label(), availability, |menu| {
        for offered in MatterKind::ALL {
            let row = menu_marked_row(menu, offered.label(), offered == kind, config);
            if row.clicked() && offered != kind {
                let clips = selection.clips();
                let own = clips.map(|clip| edit(clip.id(), PhysicsEdit::Matter(offered)));
                edits.commands.push(EditorCommand::Group(own.collect()));
            }
        }
    });
}

/// Откуда вещество берётся и чью форму оно занимает.
fn source_rows(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, physics): (&Clip, &Physics),
    availability: Availability,
    edits: &mut Edits,
) {
    let forms = selection.document().forms_beside(clip.id());
    let grip = physics.grips()[0].as_ref();
    let held = grip.and_then(|grip| grip.pieces.first()).copied();
    let knob = PhysicsKnob::ComesFrom.knob();
    let KnobKind::Choice(choice) = knob.kind() else {
        return;
    };
    let from = physics.constant(knob.id());
    let options = choice.options();
    let shown = options
        .iter()
        .find(|option| from == Some(KnobValue::Choice(option.id)));
    let shown = shown.map_or("", |option| option.name.as_str());
    combo_row(ui, config, knob.name(), shown, availability, |menu| {
        for option in options {
            let value = KnobValue::Choice(option.id);
            let is_own = from.as_ref() == Some(&value);
            if !menu_marked_row(menu, &option.name, is_own, config).clicked() || is_own {
                continue;
            }
            let values = KnobValues::from([(knob.id(), value)]);
            let mut parts = vec![edit(clip.id(), PhysicsEdit::Values(values))];
            let needs_object = ComesFrom::named(option.id.as_str()).needs_object();
            // Ближний предмет берут сразу: результат видно без второго шага.
            if let Some(nearest) = forms.first().filter(|_| needs_object && held.is_none()) {
                let object = PhysicsEdit::MatterObject(Some(nearest.id()));
                parts.push(edit(clip.id(), object));
            }
            edits.commands.push(EditorCommand::Group(parts));
        }
    });
    if !physics.comes_from().needs_object() {
        return;
    }
    if forms.is_empty() {
        note(
            ui,
            config,
            "Add a title, a shape or a picture at the same time first",
        );
        return;
    }
    let name = held.and_then(|held| selection.document().clip(held));
    let shown = name.map_or(NOTHING, Clip::title);
    combo_row(ui, config, "Object", shown, availability, |menu| {
        for form in &forms {
            // Клипы с одинаковыми именами не должны нажиматься вместе.
            menu.push_id(("form", form.id()), |menu| {
                let is_own = held == Some(form.id());
                if menu_marked_row(menu, form.title(), is_own, config).clicked() && !is_own {
                    let object = PhysicsEdit::MatterObject(Some(form.id()));
                    edits.commands.push(edit(clip.id(), object));
                }
            });
        }
    });
    let is_seen = name.is_some_and(Clip::enabled);
    if physics.comes_from() == ComesFrom::Object && is_seen {
        note(
            ui,
            config,
            "The object itself stays. To make it fall apart, disable its clip on the timeline",
        );
    }
}
