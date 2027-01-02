//! Физика в инспекторе: карточка в разделе «Animate» и страница силы.
//!
//! Физика — ещё одно движение клипа, поэтому стоит в том же списке. На первом уровне только вес, отскок и сцепление;
//! остальное лежит в свёрнутой группе.
use super::SpreadRequest;
use super::{
    creative::small_button,
    grips,
    knob_owner::{KnobOwner, PhysicsPart},
    knobs::{self, KnobPanel},
    masks::MaskPanel,
    particle_meeting::{self, ask_for_silhouette},
    particles::note,
    rows::{Edits, TALL_ROW_HEIGHT, combo_row, section_header},
    selection_view::{InspectorSelection, pack_commands},
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::{EditorCommand, PhysicsEdit},
    model::{
        media::{MediaKind, MediaSource},
        physics::{ForceKind, LinkKind, MeetingRule, Physics, PhysicsKnob, PhysicsRole},
        project::{Clip, ClipSpec, Project},
        simulation::ParticlePreset,
        time::TimeRange,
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

/// Чем может быть обычный предмет и чем — линия.
const BODY_ROLES: [(PhysicsRole, &str); 5] = [
    (PhysicsRole::Solid, "Solid"),
    (PhysicsRole::Soft, "Soft"),
    (PhysicsRole::Cloth, "Cloth"),
    (PhysicsRole::Brittle, "Breaks"),
    (PhysicsRole::Obstacle, "Obstacle"),
];
/// Графика, внутри которой есть кому падать, ещё и впускает свои детали в общий мир.
const GRAPHIC_ROLES: [(PhysicsRole, &str); 6] = [
    (PhysicsRole::Solid, "Solid"),
    (PhysicsRole::Soft, "Soft"),
    (PhysicsRole::Cloth, "Cloth"),
    (PhysicsRole::Brittle, "Breaks"),
    (PhysicsRole::Obstacle, "Obstacle"),
    (PhysicsRole::Inside, "Inside"),
];
const LINE_ROLES: [(PhysicsRole, &str); 4] = [
    (PhysicsRole::Link(LinkKind::Rope), "Rope"),
    (PhysicsRole::Link(LinkKind::Spring), "Spring"),
    (PhysicsRole::Solid, "Solid"),
    (PhysicsRole::Obstacle, "Obstacle"),
];

fn roles_of(document: &Project, clip: &Clip) -> &'static [(PhysicsRole, &'static str)] {
    let has_own_physics = |compound| document.has_physics_inside(compound);
    if clip.joins_in() || clip.compound().is_some_and(has_own_physics) {
        &GRAPHIC_ROLES
    } else if clip.suits(PhysicsRole::Link(LinkKind::Rope)) {
        &LINE_ROLES
    } else {
        &BODY_ROLES
    }
}

/// Роли, которые предлагают выделенному. По первому, кому физика подходит.
pub(super) fn offered(
    selection: &InspectorSelection<'_>,
) -> &'static [(PhysicsRole, &'static str)] {
    let mut clips = selection.clips();
    let first = clips.find(|clip| clip.can_have_body());
    first.map_or(&BODY_ROLES, |clip| roles_of(selection.document(), clip))
}

/// Есть ли среди выделенного то, чему физика подходит.
pub(super) fn fits(selection: &InspectorSelection<'_>) -> bool {
    selection.clips().any(Clip::can_have_body)
}

/// Включает физику всем, кому она подходит.
pub(super) fn turn_on(selection: &InspectorSelection<'_>, role: PhysicsRole, edits: &mut Edits) {
    let clips = selection.clips().filter(|clip| clip.suits(role));
    let wanted = clips.map(|clip| {
        let edit = match clip.physics() {
            Some(_) => PhysicsEdit::Values(role_values(role)),
            None => PhysicsEdit::Add(Box::new(Physics::new(role))),
        };
        (clip.id(), edit)
    });
    edits.spread = Some(SpreadRequest::Physics {
        role,
        edits: wanted.collect(),
    });
    // Снятому клипу сразу предлагают показать предмет: сам по себе он — прямоугольник во весь кадр. Ткани и тому, что
    // бьётся, хватает и прямоугольника: чаще всего разбить хотят саму картинку.
    if !matches!(
        role,
        PhysicsRole::Cloth | PhysicsRole::Brittle | PhysicsRole::Inside
    ) && let Some(clip) = selection.single_clip()
    {
        ask_for_silhouette(selection.document(), clip, edits);
    }
}

fn role_values(role: PhysicsRole) -> KnobValues {
    KnobValues::from([(PhysicsKnob::Acts.id(), role.value())])
}

/// Карточка физики в списке движений. Пусто, пока она выключена.
pub(super) fn show_card(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    masks: MaskPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let mut owners = selection
        .clips()
        .filter_map(|clip| Some((clip, clip.physics()?)));
    // У силы и вещества свои разделы.
    let Some((clip, physics)) = owners.find(|(clip, _)| clip.can_have_body()) else {
        return;
    };
    ui.add_space(2.0);
    ui.colored_label(config.theme.text_secondary, "Physics");
    let open = Id::new("animate-physics-open");
    let mut is_open = ui.data(|kept| kept.get_temp(open)).unwrap_or(true);
    let role = physics.role();
    let roles = roles_of(selection.document(), clip);
    let name = roles.iter().find(|(known, _)| *known == role);
    let name = name.map_or("Solid", |(_, name)| name);
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        let hint = if is_open { "Close" } else { "Tune the physics" };
        let title = row.selectable_label(is_open, name).stays_here();
        let title = title.on_hover_text(hint);
        if title.clicked() {
            is_open = !is_open;
            row.data_mut(|kept| kept.insert_temp(open, is_open));
        }
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            let hint = "Remove physics";
            if deed::leading(end, &["physics.remove"], |end| {
                small_button(end, IconKind::Trash, hint, availability, config)
            }) {
                let clips = selection
                    .clips()
                    .filter(|clip| clip.physics().is_some() && clip.can_have_body());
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
    if physics.on_keys().is_some() {
        on_keys_rows(ui, config, selection, availability, edits);
        return;
    }
    let mut chosen = role;
    ui.add_enabled_ui(availability.is_enabled(), |ui| {
        deed::leading(ui, &["physics.set", "physics.add"], |ui| {
            segmented(ui, roles, &mut chosen, config)
        });
    });
    if chosen != role {
        turn_on(selection, chosen, edits);
    }
    if let PhysicsRole::Link(link) = role {
        let own = (clip, physics, link);
        grips::show_ends(ui, config, selection, own, availability, edits);
    } else if role == PhysicsRole::Inside {
        inside_rows(ui, config, selection.document(), clip);
    } else if role != PhysicsRole::Cloth {
        particle_meeting::silhouettes(
            ui,
            config,
            (selection.document(), clip),
            masks,
            availability,
            edits,
        );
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
    if role == PhysicsRole::Solid && selection.single_clip().is_some() {
        keys_button(ui, config, selection, clip, availability, edits);
    }
    let hits = matches!(
        role,
        PhysicsRole::Solid | PhysicsRole::Soft | PhysicsRole::Brittle
    );
    if hits && selection.single_clip().is_some() {
        hit_rows(ui, config, selection, (clip, physics), availability, edits);
    }
    ui.add_space(6.0);
}

/// Графика впустила свои детали в общий мир: что это значит и что ей мешает.
fn inside_rows(ui: &mut Ui, config: &AppConfig, document: &Project, clip: &Clip) {
    let said = match document.kept_apart(clip) {
        Some(reason) => reason.to_string(),
        None => "What is inside falls together with everything around the graphic".into(),
    };
    note(ui, config, &said);
}

pub(super) fn show_knobs(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, physics, part): (&Clip, &Physics, PhysicsPart),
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
            part,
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
pub(super) fn meeting_rows(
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
    deed::leading(ui, &["physics.set"], |ui| {
        combo_row(ui, config, "Collides with", shown, availability, |menu| {
            for (offered, name) in RULES {
                if menu_marked_row(menu, name, offered == rule, config).clicked() && offered != rule
                {
                    edits.commands.push(EditorCommand::EditPhysics {
                        clip: clip.id(),
                        edit: PhysicsEdit::Values(KnobValues::from([(
                            PhysicsKnob::Meets.id(),
                            offered.value(),
                        )])),
                    });
                }
            }
        })
    });
    if rule == MeetingRule::Everything {
        return;
    }
    let others = selection.document().met_beside(clip.id());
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
            let row = menu_marked_row(ui, other.title(), is_named, config)
                .leads_to(&["physics.toggle_name"])
                .about([protocol::ObjectId::Clip(other.id().value())]);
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

/// Превращает падение в ключи, которые правят руками.
fn keys_button(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    clip: &Clip,
    availability: Availability,
    edits: &mut Edits,
) {
    if clip.falls_apart() {
        note(
            ui,
            config,
            "To turn the fall into keyframes, set Pieces to Whole",
        );
        return;
    }
    let document = selection.document();
    let sights = document.sights_of(clip.id(), selection.knowledge());
    let availability = if !clip.is_fall_known(&sights) && availability.is_enabled() {
        Availability::disabled("The fall is still being computed")
    } else {
        availability
    };
    let look = ButtonLook::Raised;
    let button = labelled_button(ui, None, "Turn into keyframes", look, availability, config)
        .leads_to(&["physics.turn_into_keys"]);
    let frame = document.settings().frame_rate().frame_duration();
    let fall = || clip.fall_takes(&sights, frame);
    if let Some((from, takes)) = button.clicked().then(fall).flatten() {
        edits.commands.push(EditorCommand::EditPhysics {
            clip: clip.id(),
            edit: PhysicsEdit::TurnIntoKeys { from, takes },
        });
    }
}

/// Карточка клипа, падение которого уже лежит на ключах. Возвращают к физике всех выделенных, у кого оно там лежит.
fn on_keys_rows(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    note(
        ui,
        config,
        "The fall is on keyframes now. Others still hit this object",
    );
    let look = ButtonLook::Raised;
    let label = "Back to physics";
    if deed::leading(ui, &["physics.return_from_keys"], |ui| {
        labelled_button(ui, None, label, look, availability, config)
    })
    .clicked()
    {
        let is_on_keys = |clip: &&Clip| clip.physics().is_some_and(|own| own.on_keys().is_some());
        let commands = selection.clips().filter(is_on_keys).map(|clip| {
            let (clip, edit) = (clip.id(), PhysicsEdit::BackToPhysics);
            EditorCommand::EditPhysics { clip, edit }
        });
        edits.commands.extend(pack_commands(commands.collect()));
    }
    ui.add_space(6.0);
}

const NOTHING: &str = "Nothing";

/// Что бывает от удара: частицы, которые лежат на таймлайне своим клипом, и звук.
fn hit_rows(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, physics): (&Clip, &Physics),
    availability: Availability,
    edits: &mut Edits,
) {
    ui.add_space(4.0);
    ui.colored_label(config.theme.text_secondary, "When it hits");
    let document = selection.document();
    let released = document.hit_particles_of(clip.id());
    let shown = released.first().map_or(NOTHING, |own| own.title());
    deed::leading(ui, &["physics.set_release"], |ui| {
        combo_row(ui, config, "Release", shown, availability, |menu| {
            let mut release = |particles: Option<Box<ClipSpec>>| {
                edits.commands.push(EditorCommand::EditPhysics {
                    clip: clip.id(),
                    edit: PhysicsEdit::Release(particles),
                });
            };
            if menu_marked_row(menu, NOTHING, released.is_empty(), config).clicked()
                && !released.is_empty()
            {
                release(None);
            }
            for preset in ParticlePreset::for_hits() {
                let mut known = released.iter().filter_map(|own| own.simulation());
                let is_own = known.any(|own| own.preset() == Some(preset.id()));
                if menu_marked_row(menu, preset.name(), is_own, config).clicked() && !is_own {
                    let frame = document.settings().frame_size();
                    let own = preset.at_hits_of(clip.id(), frame);
                    // До конца монтажа, а не клипа: клип удлинят, и новые удары тоже дадут искры.
                    let end = document.content_duration().max(clip.end());
                    let range = TimeRange::assume(clip.start(), end);
                    let spec = ClipSpec::simulation(preset.name(), own, range);
                    release(Some(Box::new(spec)));
                }
            }
        })
    });
    if !released.is_empty() {
        note(ui, config, "Tune it as its own clip on the timeline");
    }
    let sounds = document.media_sources().iter();
    let sounds: Vec<_> = sounds
        .filter(|source| source.streams().has(MediaKind::Audio))
        .collect();
    let current = physics.sound().and_then(|own| document.media_source(own));
    if sounds.is_empty() {
        note(ui, config, "Import a sound to play it at every hit");
        return;
    }
    let shown = current.map_or(NOTHING, MediaSource::name);
    let mut choose = |sound| {
        edits.commands.push(EditorCommand::EditPhysics {
            clip: clip.id(),
            edit: PhysicsEdit::Sound(sound),
        });
    };
    deed::leading(ui, &["physics.set_sound"], |ui| {
        combo_row(ui, config, "Play", shown, availability, |menu| {
            if menu_marked_row(menu, NOTHING, current.is_none(), config).clicked() {
                choose(None);
            }
            for source in &sounds {
                // Файлы с одинаковыми именами не должны нажиматься вместе.
                menu.push_id(source.id(), |menu| {
                    let is_own = physics.sound() == Some(source.id());
                    if menu_marked_row(menu, source.name(), is_own, config).clicked() {
                        choose(Some(source.id()));
                    }
                });
            }
        })
    });
    if current.is_some() {
        let hits = PhysicsPart::Hits;
        show_knobs(
            ui,
            config,
            selection,
            (clip, physics, hits),
            availability,
            edits,
        );
    }
}

/// Раздел силы или шарнира. Обычному клипу он не нужен.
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
    if let Some(joint) = clip.joint() {
        let _ = section_header(ui, config, "Connection", None, availability);
        let own = (clip, physics, joint);
        grips::show_joint(ui, config, selection, own, availability, edits);
    }
    if let Some(force) = physics.force() {
        let _ = section_header(ui, config, "Force", None, availability);
        force_kind_row(ui, config, (clip, force), availability, edits);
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
    let document = selection.document();
    if !document.has_falling_clips() {
        note(
            ui,
            config,
            "Nothing falls here yet. Select a title or a shape and add Physics in Animate",
        );
    }
}

fn force_kind_row(
    ui: &mut Ui,
    config: &AppConfig,
    (clip, force): (&Clip, ForceKind),
    availability: Availability,
    edits: &mut Edits,
) {
    deed::leading(ui, &["physics.set_force"], |ui| {
        combo_row(ui, config, "Kind", force.label(), availability, |menu| {
            for offered in ForceKind::ALL {
                let row = menu_marked_row(menu, offered.label(), offered == force, config);
                if row.clicked() && offered != force {
                    edits.commands.push(EditorCommand::EditPhysics {
                        clip: clip.id(),
                        edit: PhysicsEdit::Force(offered),
                    });
                }
            }
        })
    });
}
