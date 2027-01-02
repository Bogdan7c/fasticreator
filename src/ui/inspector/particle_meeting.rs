//! Раздел «Meets the footage»: на кого частицы садятся и за кого уходят. Клип выбирают по имени, а человека на
//! снятом показывают прямо на картинке.
use super::{
    masks::{MaskPanel, MaskRequest, add_mask_menu, object_networks},
    object_mask::{progress_note, progress_row},
    particles::note,
    rows::{Edits, TALL_ROW_HEIGHT, combo_row, section_header},
    selection_view::InspectorSelection,
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::{EditorCommand, ParticlesEdit},
    model::{
        mask::MaskOwner,
        project::{Clip, Project},
        simulation::{MeetingKind, Simulation},
    },
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        menu::menu_marked_row,
    },
};
use egui::{Align, Layout, Ui, Vec2};

const NOBODY: &str = "Nothing";
const NO_OBJECTS: &str =
    "Put a video, a photo or a title under the particles, and they will land on it";

const fn label_of(kind: MeetingKind) -> &'static str {
    match kind {
        MeetingKind::LandsOn => "Lands on",
        MeetingKind::GoesBehind => "Goes behind",
    }
}

/// Строки выбора. Ручки посадки стоят под ними.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, simulation): (&Clip, &Simulation),
    panel: MaskPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let _ = section_header(ui, config, "Meets the footage", None, availability);
    let document = selection.document();
    let offered = document.particle_objects_for(clip.id());
    if offered.is_empty() && document.forms_around(clip).is_empty() {
        note(ui, config, NO_OBJECTS);
        return;
    }
    for kind in MeetingKind::BOTH {
        let met = simulation.met(kind);
        let current = met.iter().find_map(|piece| document.clip(*piece));
        let mut chosen = None;
        let shown = current.map_or(NOBODY, Clip::title);
        deed::leading(ui, &["particles.set_meeting"], |ui| {
            combo_row(ui, config, label_of(kind), shown, availability, |menu| {
                if menu_marked_row(menu, NOBODY, met.is_empty(), config).clicked() {
                    chosen = Some(None);
                }
                for other in &offered {
                    // Клипы с одинаковыми именами не должны нажиматься вместе.
                    menu.push_id(other.id(), |menu| {
                        let is_own = met.contains(&other.id());
                        let row = menu_marked_row(menu, other.title(), is_own, config);
                        let row = row.about([protocol::ObjectId::Clip(other.id().value())]);
                        if row.clicked() {
                            chosen = Some(Some(*other));
                        }
                    });
                }
            })
        });
        let Some(object) = chosen else {
            continue;
        };
        if let Some(object) = object {
            ask_for_silhouette(document, object, edits);
        }
        edits.commands.push(EditorCommand::EditParticles {
            clip: clip.id(),
            edit: ParticlesEdit::Meeting {
                kind,
                object: object.map(Clip::id),
            },
        });
    }
    silhouettes(ui, config, (document, clip), panel, availability, edits);
}

/// На снятом предмет ещё не показали: сразу после выбора его показывают на картинке.
pub(super) fn ask_for_silhouette(document: &Project, object: &Clip, edits: &mut Edits) {
    if document.needs_silhouette(object) {
        edits.mask = Some(MaskRequest::ShowObject {
            clip: object.id(),
            owner: MaskOwner::Silhouette,
        });
    }
}

/// Что с силуэтами снятых клипов: не показан, вырезается, готов.
pub(super) fn silhouettes(
    ui: &mut Ui,
    config: &AppConfig,
    (document, clip): (&Project, &Clip),
    panel: MaskPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let owner = MaskOwner::Silhouette;
    for object in document.forms_around(clip) {
        ui.push_id(("silhouette", object.id()), |ui| {
            let is_showing = panel.tool.showing() == Some((object.id(), owner));
            if is_showing {
                note(
                    ui,
                    config,
                    &format!("Click the object in the viewer: {}", object.title()),
                );
            }
            let own = object.silhouette().masks();
            if is_showing || own.iter().any(|mask| mask.object().is_some()) {
                object_networks(ui, config, &panel.cutouts.network, edits);
            }
            if !is_showing && document.needs_silhouette(object) {
                missing_row(ui, config, object, panel, availability, edits);
            }
            for mask in own {
                progress_row(ui, config, mask, panel.cutouts, edits);
                if let Some(text) = progress_note(mask, panel.cutouts) {
                    note(ui, config, &text);
                }
            }
        });
    }
}

/// У снятого клипа ещё нет формы: предмет показывают на картинке или обводят фигурой.
fn missing_row(
    ui: &mut Ui,
    config: &AppConfig,
    object: &Clip,
    panel: MaskPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    note(
        ui,
        config,
        &format!("Show which object in {} counts", object.title()),
    );
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        let mut button =
            |label| labelled_button(row, None, label, ButtonLook::Raised, availability, config);
        if button("Show the object").clicked() {
            edits.mask = Some(MaskRequest::ShowObject {
                clip: object.id(),
                owner: MaskOwner::Silhouette,
            });
        }
        let shape = button("Use a shape");
        add_mask_menu(&shape, config, object, MaskOwner::Silhouette, panel, edits);
    });
}
