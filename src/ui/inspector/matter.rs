//! Вода, песок и снег в инспекторе: что это, откуда берётся и с кем сталкивается.
use super::{
    knob_owner::PhysicsPart,
    particles::note,
    physics::{meeting_rows, show_knobs},
    rows::{Edits, combo_row, section_header},
    selection_view::InspectorSelection,
};
use crate::widgets::deed;
use crate::{
    config::AppConfig,
    editor::{EditorCommand, PhysicsEdit},
    model::{
        ids::ClipId,
        physics::{ComesFrom, MatterKind, Physics, PhysicsKnob},
        project::{Clip, ClipEdge, LinkPolicy},
    },
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        menu::menu_marked_row,
    },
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
    deed::leading(ui, &["physics.set_matter"], |ui| {
        combo_row(ui, config, "Kind", kind.label(), availability, |menu| {
            for offered in MatterKind::ALL {
                let row = menu_marked_row(menu, offered.label(), offered == kind, config);
                if row.clicked() && offered != kind {
                    let clips = selection.clips();
                    let own = clips.map(|clip| edit(clip.id(), PhysicsEdit::Matter(offered)));
                    edits.commands.push(EditorCommand::Group(own.collect()));
                }
            }
        })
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
    // Дым внутри предмета не удержать: налить его некуда.
    let is_gas = physics.matter().is_some_and(MatterKind::is_gas);
    let suits = |id: &str| !is_gas || ComesFrom::named(id) != ComesFrom::Fills;
    let options = choice.options().iter();
    let options: Vec<_> = options.filter(|own| suits(own.id.as_str())).collect();
    let shown = options
        .iter()
        .find(|option| from == Some(KnobValue::Choice(option.id)));
    let shown = shown.map_or("", |option| option.name.as_str());
    // Ближний предмет берут той же правкой.
    deed::leading(ui, &["physics.set", "physics.set_matter_object"], |ui| {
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
        })
    });
    if !physics.comes_from().needs_object() {
        return;
    }
    if forms.is_empty() && held.is_none() {
        note(
            ui,
            config,
            "Add a title, a shape or a picture at the same time first",
        );
        return;
    }
    let name = held.and_then(|held| selection.document().clip(held));
    let shown = name.map_or(NOTHING, Clip::title);
    deed::leading(ui, &["physics.set_matter_object"], |ui| {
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
        })
    });
    let Some(object) = name.filter(|_| physics.comes_from() == ComesFrom::Object) else {
        return;
    };
    // Рассыпаться должен сам предмет: пока он виден, песок сыплется из-за него.
    let is_seen_together = object.start() < clip.end() && clip.start() < object.end();
    if !is_seen_together {
        return;
    }
    let label = if object.enabled() {
        "Hide the object itself"
    } else {
        "Show the object itself"
    };
    let look = ButtonLook::Raised;
    if deed::leading(ui, &["clip.set_enabled", "clip.trim"], |ui| {
        labelled_button(ui, None, label, look, availability, config)
    })
    .clicked()
    {
        edits.commands.push(give_way(object, clip));
    }
}

/// Правка, после которой предмет не виден вместе с веществом `matter`, а спрятанный виден снова.
fn give_way(object: &Clip, matter: &Clip) -> EditorCommand {
    // Предмет, который до того стоял сам, стоит дальше: он кончается там, где начал рассыпаться.
    if object.enabled() && object.start() < matter.start() {
        return EditorCommand::TrimClip {
            clip: object.id(),
            edge: ClipEdge::End,
            at: matter.start(),
        };
    }
    EditorCommand::SetClipsEnabled {
        clips: vec![object.id()],
        enabled: !object.enabled(),
        links: LinkPolicy::IgnoreLinks,
    }
}
