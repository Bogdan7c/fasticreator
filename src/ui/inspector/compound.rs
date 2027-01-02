//! Составной клип в инспекторе: имя, вход внутрь и связь с копиями.

use super::rows::{Edits, label_column, section_header};
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::editor::{CompoundEdit, EditorAction, EditorCommand};
use crate::model::ids::CompoundId;
use crate::model::project::{Clip, Project};
use crate::ui::editor_request::EditorActionRequest;
use crate::widgets::control::Availability;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::widgets::spoken;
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
    let Some(id) = shown(selection) else { return };
    let (title, open) = if document.is_graphic(id) {
        ("Graphic", "Open graphic")
    } else {
        ("Compound clip", "Open")
    };
    section_header(ui, config, title, None, availability);
    let whom = [protocol::ObjectId::Compound(id.value())];
    deed::about(ui, whom, |ui| name_row(ui, config, id, document, edits));
    let shared = selection
        .clips()
        .any(|clip| document.shares_compound(clip.id()));
    ui.horizontal_wrapped(|row| {
        for (label, request, offered) in [
            (open, EditorActionRequest::OpenCompound, true),
            (
                "Make independent",
                EditorActionRequest::MakeCompoundIndependent,
                availability.is_enabled(),
            ),
            (
                "Break apart",
                EditorActionRequest::BreakApartCompound,
                availability.is_enabled(),
            ),
        ] {
            // Единственной копии отделяться не от чего.
            if request == EditorActionRequest::MakeCompoundIndependent && !shared {
                continue;
            }
            if row
                .add_enabled(offered, Button::new(label))
                .leads_to(request.leads_to())
                .clicked()
            {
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

/// Составной клип, раздел которого показан.
pub(super) fn shown(selection: &InspectorSelection<'_>) -> Option<CompoundId> {
    let mut chosen = selection.clips().map(Clip::compound);
    let first = chosen.next()??;
    chosen.all(|other| other == Some(first)).then_some(first)
}

/// Имя, которое набирают.
#[derive(Clone)]
struct NameDraft {
    compound: CompoundId,
    text: String,
}

impl NameDraft {
    fn id() -> egui::Id {
        egui::Id::new("compound-name-draft")
    }

    fn of(ui: &Ui, compound: CompoundId) -> Option<Self> {
        let draft: Option<Self> = ui.data(|kept| kept.get_temp(Self::id()));
        draft.filter(|draft| draft.compound == compound)
    }

    /// `None` — имя пустое или прежнее.
    fn rename(self, document: &Project) -> Option<EditorAction> {
        let current = document.compound(self.compound)?.name();
        let typed = self.text.trim();
        (!typed.is_empty() && typed != current).then(|| {
            EditorAction::Command(EditorCommand::Compound(CompoundEdit::Rename {
                compound: self.compound,
                name: typed.to_owned(),
            }))
        })
    }
}

/// Поле исчезло вместе с выделением и сказать «меня оставили» не успело: набранное всё равно
/// уходит в документ.
pub(super) fn finish_abandoned_name(
    ui: &Ui,
    selection: &InspectorSelection<'_>,
    document: &Project,
) -> Option<EditorAction> {
    let draft: NameDraft = ui.data(|kept| kept.get_temp(NameDraft::id()))?;
    if shown(selection) == Some(draft.compound) {
        return None;
    }
    ui.data_mut(|kept| kept.remove::<NameDraft>(NameDraft::id()));
    draft.rename(document)
}

/// Имя общее у всех копий. Набор уходит в документ целиком: по Enter или когда поле оставили.
fn name_row(
    ui: &mut Ui,
    config: &AppConfig,
    compound: CompoundId,
    document: &Project,
    edits: &mut Edits,
) {
    let mut draft = NameDraft::of(ui, compound).unwrap_or_else(|| {
        let name = document.compound(compound).map(|found| found.name());
        NameDraft {
            compound,
            text: name.unwrap_or_default().to_owned(),
        }
    });
    ui.horizontal(|row| {
        label_column(row, "Name", config);
        let size = Vec2::new(row.available_width(), NAME_HEIGHT);
        let edit = TextEdit::singleline(&mut draft.text).vertical_align(Align::Center);
        let field = spoken::called(row, "Name", |row| row.add_sized(size, edit));
        if field.has_focus() {
            row.data_mut(|kept| kept.insert_temp(NameDraft::id(), draft));
            return;
        }
        row.data_mut(|kept| kept.remove::<NameDraft>(NameDraft::id()));
        let cancelled = row.input(|input| input.key_pressed(Key::Escape));
        if field.lost_focus() && !cancelled {
            edits.ready.extend(draft.rename(document));
        }
    });
}
