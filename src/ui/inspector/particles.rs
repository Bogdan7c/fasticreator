//! Раздел «Particles»: пять ручек на виду, остальное по свёрнутым группам. Под ними — силы.
use super::{
    creative::small_button,
    knob_owner::{KnobOwner, ParticlesPart},
    knobs::{self, KnobPanel},
    masks::MaskPanel,
    particle_meeting,
    rows::{
        Edits, HeaderButton, NumberChip, TALL_ROW_HEIGHT, combo_row, number_chips, section_header,
        section_header_with,
    },
    selection_view::InspectorSelection,
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::{EditorCommand, ParticlesEdit},
    model::{
        mask::MaskVector,
        media::MediaSource,
        project::Clip,
        simulation::{
            ForceNumber, ForcePush, ParticleOrigin, ParticlePicture, ParticleShape, Simulation,
        },
    },
    state::{last_choice::LastChoice, particle_desk::ParticleDesk},
    widgets::{
        control::Availability,
        icons::IconKind,
        menu::{menu_header, menu_marked_row, menu_row},
    },
};
use egui::{Align, Label, Layout, RichText, Ui, Vec2};

const NO_SOURCE: &str = "Draw a shape or add a title, and the particles will fly from it";
const NOTE_SIZE: f32 = 11.0;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    panel: MaskPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let Some(simulation) = clip.simulation() else {
        return;
    };
    let _ = section_header(ui, config, "Particles", None, availability);
    let frame = selection.document().settings().frame_size();
    let show_part = |ui: &mut Ui, part, edits: &mut Edits| {
        let panel = KnobPanel {
            config,
            owner: KnobOwner::Particles {
                selection,
                clip,
                simulation,
                part,
            },
            availability,
            frame_aspect: frame.aspect_ratio(),
        };
        knobs::show(ui, &panel, edits);
    };
    show_part(ui, ParticlesPart::First, edits);
    let at = clip.local_time(selection.playhead());
    if simulation.shape_at(at) == ParticleShape::Picture {
        picture_row(
            ui,
            config,
            selection,
            (clip, simulation),
            availability,
            edits,
        );
    }
    if simulation.origin_at(at).needs_clip() {
        source_row(
            ui,
            config,
            selection,
            (clip, simulation),
            availability,
            edits,
        );
    }
    show_part(ui, ParticlesPart::Rest, edits);
    particle_meeting::show(
        ui,
        config,
        selection,
        (clip, simulation),
        panel,
        availability,
        edits,
    );
    show_part(ui, ParticlesPart::Meeting, edits);
    show_forces(
        ui,
        config,
        selection,
        (clip, simulation),
        panel.particles,
        availability,
        edits,
    );
}

pub(super) fn note(ui: &mut Ui, config: &AppConfig, text: &str) {
    let text = RichText::new(text).color(config.theme.text_secondary);
    ui.add(Label::new(text.size(NOTE_SIZE)).wrap());
}

/// С какого клипа летят частицы.
fn source_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, simulation): (&Clip, &Simulation),
    availability: Availability,
    edits: &mut Edits,
) {
    let document = selection.document();
    let offered = document.particle_sources_for(clip.id());
    let is_own = |other: &Clip| simulation.source().contains(&other.id());
    let mut pieces = simulation.source().iter();
    let current = pieces.find_map(|piece| document.clip(*piece));
    if offered.is_empty() && current.is_none() {
        note(ui, config, NO_SOURCE);
        return;
    }
    let shown = current.map_or("Choose an object", Clip::title);
    deed::leading(ui, &["particles.set_source"], |ui| {
        combo_row(ui, config, "Object", shown, availability, |menu| {
            for other in offered {
                // Клипы с одинаковыми именами не должны нажиматься вместе.
                menu.push_id(other.id(), |menu| {
                    let row = menu_marked_row(menu, other.title(), is_own(other), config);
                    if row.clicked() && !is_own(other) {
                        particle_meeting::ask_for_silhouette(document, other, edits);
                        edits.commands.push(EditorCommand::EditParticles {
                            clip: clip.id(),
                            edit: ParticlesEdit::Source(other.id()),
                        });
                    }
                });
            }
        })
    });
}

/// Чем нарисована каждая частица: файлом проекта или клипом рядом.
fn picture_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, simulation): (&Clip, &Simulation),
    availability: Availability,
    edits: &mut Edits,
) {
    let document = selection.document();
    let clips = document.particle_pictures_for(clip.id());
    let files: Vec<&MediaSource> = document
        .media_sources()
        .iter()
        .filter(|source| source.frame_size().is_some())
        .collect();
    let picture = simulation.picture();
    let shown = match picture {
        Some(ParticlePicture::Media(media)) => document.media_source(*media).map(MediaSource::name),
        Some(ParticlePicture::Clips(pieces)) => {
            let mut pieces = pieces.iter();
            pieces.find_map(|piece| Some(document.clip(*piece)?.title()))
        }
        None => None,
    };
    let mut chosen = None;
    let mut asks_for_file = false;
    let shown = shown.unwrap_or("Choose a picture");
    deed::leading(ui, &["particles.use_media", "particles.use_clip"], |ui| {
        combo_row(ui, config, "Picture", shown, availability, |menu| {
            let other = menu_row(menu, "Open a file…", config);
            asks_for_file = other
                .leads_to(&["media.import", "particles.use_media"])
                .clicked();
            // Файл и его клип на таймлайне зовут одинаково: без заголовков их было бы не различить.
            if !files.is_empty() {
                menu_header(menu, "Project files", config);
            }
            for file in &files {
                menu.push_id(file.id(), |menu| {
                    let is_own = picture == Some(&ParticlePicture::Media(file.id()));
                    let row = menu_marked_row(menu, file.name(), is_own, config);
                    if row.leads_to(&["particles.use_media"]).clicked() && !is_own {
                        chosen = Some(ParticlesEdit::Media(file.id()));
                    }
                });
            }
            if !clips.is_empty() {
                menu_header(menu, "Clips on the timeline", config);
            }
            for other in &clips {
                menu.push_id(other.id(), |menu| {
                    let is_own = matches!(picture,
                    Some(ParticlePicture::Clips(pieces)) if pieces.contains(&other.id()));
                    let row = menu_marked_row(menu, other.title(), is_own, config);
                    if row.leads_to(&["particles.use_clip"]).clicked() && !is_own {
                        chosen = Some(ParticlesEdit::Clip(other.id()));
                    }
                });
            }
        })
    });
    if asks_for_file {
        edits.particle_file = Some(clip.id());
    }
    edits
        .commands
        .extend(chosen.map(|edit| EditorCommand::EditParticles {
            clip: clip.id(),
            edit,
        }));
}

fn show_forces(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, simulation): (&Clip, &Simulation),
    desk: &ParticleDesk,
    availability: Availability,
    edits: &mut Edits,
) {
    let button = HeaderButton {
        icon: IconKind::Plus,
        label: "Add force",
    };
    let button = deed::leading(ui, &["particles.add_force"], |ui| {
        section_header_with(ui, config, "Forces", Some(button), availability)
    });
    if button.is_some_and(|button| button.clicked()) {
        edits
            .commands
            .push(first_force(selection, clip, simulation));
    }
    let Some(open) = desk.open_of(clip) else {
        return;
    };
    edits.in_sight.push(LastChoice::Force {
        clip: clip.id(),
        force: open,
    });
    let forces: Vec<ForceNumber> = simulation.forces().collect();
    if forces.len() > 1 {
        let chips = forces.iter().map(|force| NumberChip {
            number: simulation.force_label(*force),
            name: simulation.force_name(*force),
            is_chosen: *force == open,
        });
        if let Some(place) = number_chips(ui, chips) {
            edits.force = Some((clip.id(), forces[place]));
        }
    }
    let named = (open, simulation.force_name(open));
    let whom = protocol::ObjectId::Force {
        clip: clip.id().value(),
        force: open.value(),
    };
    deed::about(ui, [whom], |ui| {
        force_header(ui, config, clip, named, availability, edits)
    });
    let knobs = simulation.force_knobs(open, clip.local_time(selection.playhead()));
    let frame = selection.document().settings().frame_size();
    let panel = KnobPanel {
        config,
        owner: KnobOwner::Force {
            selection,
            clip,
            knobs: &knobs,
        },
        availability,
        frame_aspect: frame.aspect_ratio(),
    };
    knobs::show(ui, &panel, edits);
}

/// Новая сила встаёт посередине кадра, где бы ни стоял сам клип: видно и её, и что она делает.
fn first_force(
    selection: &InspectorSelection<'_>,
    clip: &Clip,
    simulation: &Simulation,
) -> EditorCommand {
    let at = selection.playhead();
    let frame = selection.document().settings().frame_size();
    let shown = clip.shown_style_at(
        at,
        &selection
            .document()
            .sights_of(clip.id(), selection.knowledge()),
    );
    let middle = shown.untouched(MaskVector::ZERO);
    let place = if middle.is_finite() {
        middle
    } else {
        MaskVector::ZERO
    };
    // Искры летят из точки вверх: посередине кадра сила оказалась бы на самом источнике.
    let is_aimed = simulation.origin_at(clip.local_time(at)) == ParticleOrigin::Point;
    let radius = Simulation::usual_reach(frame);
    let place = if is_aimed {
        place.minus(MaskVector::new(0.0, radius))
    } else {
        place
    };
    EditorCommand::EditParticles {
        clip: clip.id(),
        edit: ParticlesEdit::AddForce {
            push: ForcePush::Attract,
            place,
            radius,
        },
    }
}

fn force_header(
    ui: &mut Ui,
    config: &AppConfig,
    clip: &Clip,
    (force, name): (ForceNumber, String),
    availability: Availability,
    edits: &mut Edits,
) {
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        row.label(RichText::new(name).color(config.theme.text_primary));
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            if deed::leading(end, &["particles.remove_force"], |end| {
                small_button(end, IconKind::Trash, "Remove force", availability, config)
            }) {
                edits.commands.push(EditorCommand::EditParticles {
                    clip: clip.id(),
                    edit: ParticlesEdit::RemoveForce(force),
                });
            }
        });
    });
}
