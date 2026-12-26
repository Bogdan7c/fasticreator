//! Физика в инспекторе: карточка в разделе «Animate» и страница силы.
//!
//! Физика — ещё одно движение клипа, поэтому стоит в том же списке. На первом уровне только вес, отскок и сцепление;
//! остальное лежит в свёрнутой группе.
use super::{
    creative::small_button,
    knob_owner::KnobOwner,
    knobs::{self, KnobPanel},
    particles::note,
    rows::{Edits, TALL_ROW_HEIGHT, combo_row, section_header},
    selection_view::{InspectorSelection, pack_commands},
};
use crate::{
    config::AppConfig,
    editor::{EditorCommand, PhysicsEdit},
    model::{
        physics::{ForceKind, MeetingRule, Physics, PhysicsKnob, PhysicsRole},
        project::Clip,
    },
    ui::preview::physics_canvas::picking_id,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        icons::IconKind,
        menu::menu_marked_row,
        segmented::segmented,
    },
};
use effect_catalog::KnobValues;
use egui::{Align, Id, Layout, Ui, Vec2};

/// Чем может быть обычный предмет.
pub(super) const ROLES: [(PhysicsRole, &str); 2] = [
    (PhysicsRole::Solid, "Solid"),
    (PhysicsRole::Obstacle, "Obstacle"),
];

/// Есть ли среди выделенного то, чему физика подходит.
pub(super) fn fits(selection: &InspectorSelection<'_>) -> bool {
    selection.clips().any(Clip::can_have_body)
}

/// Команда, которая включает физику всем, кому она подходит.
pub(super) fn turn_on(
    selection: &InspectorSelection<'_>,
    role: PhysicsRole,
) -> Option<EditorCommand> {
    let clips = selection.clips().filter(|clip| clip.can_have_body());
    let commands = clips.map(|clip| {
        let edit = match clip.physics() {
            Some(_) => PhysicsEdit::Values(role_values(role)),
            None => PhysicsEdit::Add(Box::new(Physics::new(role))),
        };
        EditorCommand::EditPhysics {
            clip: clip.id(),
            edit,
        }
    });
    pack_commands(commands.collect())
}

fn role_values(role: PhysicsRole) -> KnobValues {
    KnobValues::from([(PhysicsKnob::Acts.id(), role.value())])
}

/// Карточка физики в списке движений. Пусто, пока она выключена.
pub(super) fn show_card(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let mut owners = selection
        .clips()
        .filter_map(|clip| Some((clip, clip.physics()?)));
    let Some((clip, physics)) = owners.find(|(clip, _)| !clip.is_force()) else {
        return;
    };
    ui.add_space(2.0);
    ui.colored_label(config.theme.text_secondary, "Physics");
    let open = Id::new("animate-physics-open");
    let mut is_open = ui.data(|kept| kept.get_temp(open)).unwrap_or(true);
    let role = physics.role();
    let name = ROLES.iter().find(|(known, _)| *known == role);
    let name = name.map_or("Solid", |(_, name)| name);
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        let hint = if is_open { "Close" } else { "Tune the physics" };
        let title = row.selectable_label(is_open, name).on_hover_text(hint);
        if title.clicked() {
            is_open = !is_open;
            row.data_mut(|kept| kept.insert_temp(open, is_open));
        }
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            let hint = "Remove physics";
            if small_button(end, IconKind::Trash, hint, availability, config) {
                let clips = selection
                    .clips()
                    .filter(|clip| clip.physics().is_some() && !clip.is_force());
                let commands = clips.map(|clip| EditorCommand::EditPhysics {
                    clip: clip.id(),
                    edit: PhysicsEdit::Remove,
                });
                edits.commands.extend(pack_commands(commands.collect()));
            }
        });
    });
    if !is_open {
        return;
    }
    let mut chosen = role;
    ui.add_enabled_ui(availability.is_enabled(), |ui| {
        segmented(ui, &ROLES, &mut chosen, config);
    });
    if chosen != role {
        edits.commands.extend(turn_on(selection, chosen));
    }
    show_knobs(ui, config, selection, (clip, physics), availability, edits);
    meeting_rows(ui, config, selection, (clip, physics), availability, edits);
    ui.add_space(6.0);
}

fn show_knobs(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, physics): (&Clip, &Physics),
    availability: Availability,
    edits: &mut Edits,
) {
    let frame = selection.document().settings().frame_size();
    let panel = KnobPanel {
        config,
        owner: KnobOwner::Physics {
            selection,
            clip,
            physics,
        },
        availability,
        frame_aspect: frame.aspect_ratio(),
    };
    knobs::show(ui, &panel, edits);
}

const RULES: [(MeetingRule, &str); 3] = [
    (MeetingRule::Everything, "Everything"),
    (MeetingRule::Only, "Only…"),
    (MeetingRule::Except, "Everything except…"),
];

/// С кем предмет сталкивается. Имена — те же предметы, что обведены на картинке.
fn meeting_rows(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, physics): (&Clip, &Physics),
    availability: Availability,
    edits: &mut Edits,
) {
    // Списки у разных клипов свои: вместе их не правят.
    if selection.single_clip().is_none() {
        return;
    }
    let rule = physics.meeting_rule();
    let shown = RULES.iter().find(|(known, _)| *known == rule);
    let shown = shown.map_or("", |(_, name)| name);
    combo_row(ui, config, "Collides with", shown, availability, |menu| {
        for (offered, name) in RULES {
            if menu_marked_row(menu, name, offered == rule, config).clicked() && offered != rule {
                edits.commands.push(EditorCommand::EditPhysics {
                    clip: clip.id(),
                    edit: PhysicsEdit::Values(KnobValues::from([(
                        PhysicsKnob::Meets.id(),
                        offered.value(),
                    )])),
                });
            }
        }
    });
    if rule == MeetingRule::Everything {
        return;
    }
    let others = selection.document().bodies_beside(clip.id());
    if others.is_empty() {
        note(ui, config, "Nothing else here takes part in physics");
        return;
    }
    let picking = picking_id();
    let own = clip.id().value();
    let mut picks = ui.data(|kept| kept.get_temp(picking)) == Some(own);
    let button = labelled_button(
        ui,
        None,
        "Pick in the viewer",
        if picks {
            ButtonLook::Contrast
        } else {
            ButtonLook::Raised
        },
        availability,
        config,
    );
    if button.clicked() {
        picks = !picks;
        ui.data_mut(|kept| {
            if picks {
                kept.insert_temp(picking, own);
            } else {
                kept.remove_temp::<u64>(picking);
            }
        });
    }
    if picks {
        note(
            ui,
            config,
            "Click the objects in the viewer. Click the button again when you are done",
        );
    }
    for other in others {
        // Клипы с одинаковыми именами не должны нажиматься вместе.
        ui.push_id(("met", other.id()), |ui| {
            let is_named = physics.named().contains(&other.id());
            let row = menu_marked_row(ui, other.title(), is_named, config);
            if row.clicked() && availability.is_enabled() {
                edits.commands.push(toggle(clip, other));
            }
        });
    }
}

/// Называет предмет в «Collides with» или вычёркивает его.
fn toggle(clip: &Clip, other: &Clip) -> EditorCommand {
    EditorCommand::EditPhysics {
        clip: clip.id(),
        edit: PhysicsEdit::ToggleName(other.id()),
    }
}

/// Раздел силы. Обычному клипу он не нужен.
pub(super) fn show_force(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let mut clips = selection.clips();
    let Some((clip, physics)) = clips.find_map(|clip| Some((clip, clip.physics()?))) else {
        return;
    };
    let Some(force) = physics.force() else {
        return;
    };
    let _ = section_header(ui, config, "Force", None, availability);
    combo_row(ui, config, "Kind", force.label(), availability, |menu| {
        for offered in ForceKind::ALL {
            let row = menu_marked_row(menu, offered.label(), offered == force, config);
            if row.clicked() && offered != force {
                edits.commands.push(EditorCommand::EditPhysics {
                    clip: clip.id(),
                    edit: PhysicsEdit::Values(role_values(PhysicsRole::Force(offered))),
                });
            }
        }
    });
    show_knobs(ui, config, selection, (clip, physics), availability, edits);
    let document = selection.document();
    if !document.has_falling_clips() {
        note(
            ui,
            config,
            "Nothing falls here yet. Select a title or a shape and add Physics in Animate",
        );
    }
}
