//! Составной клип в инспекторе: имя, вход внутрь и связь с копиями.

use super::rows::{Edits, label_column, section_header};
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::editor::{CompoundEdit, EditorAction, EditorCommand};
use crate::model::ids::CompoundId;
use crate::model::project::{Clip, Project};
use crate::ui::editor_request::EditorActionRequest;
use crate::widgets::control::Availability;
use egui::{Align, Button, Key, TextEdit, Ui, Vec2};

const NAME_HEIGHT: f32 = 22.0;

/// Показывается, когда выделен один составной клип — сам или вместе со своим звуком.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    document: &Project,
    availability: Availability,
    edits: &mut Edits,
) {
    let mut chosen = selection.clips().filter_map(Clip::compound);
    let Some(id) = chosen.next() else { return };
    if chosen.any(|other| other != id) || selection.clips().any(|clip| clip.compound().is_none()) {
        return;
    }
    let Some(compound) = document.compound(id) else {
        return;
    };
    section_header(ui, config, "Compound clip", None, availability);
    name_row(ui, config, id, compound.name(), edits);
    let shared = selection
        .clips()
        .any(|clip| document.shares_compound(clip.id()));
    ui.horizontal_wrapped(|row| {
        for (label, request, offered) in [
            ("Open", EditorActionRequest::OpenCompound, true),
            (
                "Make independent",
                EditorActionRequest::MakeCompoundIndependent,
                shared && availability.is_enabled(),
            ),
            (
                "Break apart",
                EditorActionRequest::BreakApartCompound,
                availability.is_enabled(),
            ),
        ] {
            if row.add_enabled(offered, Button::new(label)).clicked() {
                edits.request = Some(request);
            }
        }
    });
    if shared {
        ui.colored_label(
            config.theme.text_secondary,
            "Other clips show the same content: changes inside appear in all of them.",
        );
    }
}

/// Имя общее у всех копий. Набор уходит в документ целиком: по Enter или когда поле оставили.
fn name_row(ui: &mut Ui, config: &AppConfig, id: CompoundId, name: &str, edits: &mut Edits) {
    let draft_id = ui.make_persistent_id(("compound-name", id.value()));
    let mut draft = ui
        .data(|data| data.get_temp::<String>(draft_id))
        .unwrap_or_else(|| name.to_owned());
    ui.horizontal(|row| {
        label_column(row, "Name", config);
        let size = Vec2::new(row.available_width(), NAME_HEIGHT);
        let edit = TextEdit::singleline(&mut draft).vertical_align(Align::Center);
        let field = row.add_sized(size, edit);
        let cancelled = row.input(|input| input.key_pressed(Key::Escape));
        if field.lost_focus() && !cancelled && draft.trim() != name && !draft.trim().is_empty() {
            let rename = CompoundEdit::Rename {
                compound: id,
                name: draft.clone(),
            };
            let command = EditorCommand::Compound(rename);
            edits.ready.push(EditorAction::Command(command));
        }
        if field.has_focus() {
            row.data_mut(|data| data.insert_temp(draft_id, draft));
        } else {
            row.data_mut(|data| data.remove::<String>(draft_id));
        }
    });
}
