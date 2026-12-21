//! Титры, эффекты и переходы из библиотеки: выбирает клип и отправляет команду документу.

use super::EditorApp;
use crate::editor::{EditorAction, EditorCommand};
use crate::library::{DEFAULT_TEXT_DURATION, DEFAULT_TRANSITION_DURATION};
use crate::model::creative::{EffectKind, TransitionKind};
use crate::model::effects::EffectTarget;
use crate::model::ids::ClipId;
use crate::model::project::{ClipSpec, Project};
use crate::model::time::{Time, TimeRange};
use crate::ui::notices;

impl EditorApp {
    pub(super) fn create_title(&mut self) {
        let range = self.new_text_range();
        self.insert_text(ClipSpec::text("Title", "Title", range));
    }

    pub(super) fn create_subtitle(&mut self) {
        let range = self.new_text_range();
        self.insert_text(ClipSpec::subtitle("Subtitle", "Subtitle", range));
    }

    /// Новый текст появляется под плейхедом.
    fn new_text_range(&self) -> TimeRange {
        let start = self.state.player.playhead().max(Time::ZERO);
        TimeRange::assume(
            start,
            Time::from_ticks(start.ticks().saturating_add(DEFAULT_TEXT_DURATION.ticks())),
        )
    }

    fn insert_text(&mut self, spec: ClipSpec) {
        self.apply_actions(vec![EditorAction::Command(
            EditorCommand::InsertClipOnNewTrack { spec, below: None },
        )]);
    }

    /// Назначает эффект выделенному клипу или связанному с ним звуку.
    pub(super) fn add_effect_to_selection(&mut self, kind: EffectKind) {
        let target = kind.target().unwrap_or(EffectTarget::Picture);
        let selected = self.state.selection().clips();
        let Some(clip) = self.controller.document().effect_receiver(selected, target) else {
            self.state.notify(match (selected.is_empty(), target) {
                (true, _) => "Select a clip first.",
                (false, EffectTarget::Picture) => "The selected clip has no picture.",
                (false, EffectTarget::Sound) => "The selected clip has no sound.",
            });
            return;
        };
        self.apply_actions(vec![EditorAction::Command(EditorCommand::AddClipEffect {
            clip,
            kind,
        })]);
    }

    pub(super) fn add_lut_to_selection(&mut self) {
        if let Some(file) = self.save.pick_lut_file() {
            self.add_effect_to_selection(EffectKind::Lut { file });
        }
    }

    /// Ставит переход на склейку у выделенного клипа. Повторный выбор меняет вид перехода,
    /// а связанный звук двух клипов сводится той же длительностью.
    pub(super) fn add_transition_to_selection(&mut self, kind: TransitionKind) {
        let document = self.controller.document();
        let playhead = self.state.player.playhead();
        let selected = self.state.selection().clips();
        let cut = match document.transition_cut(selected, playhead) {
            Ok(cut) => cut,
            Err(error) => {
                self.state.notify(notices::clip_error_text(error));
                return;
            }
        };
        let command = match transition_command(document, cut, &kind) {
            replace @ EditorCommand::SetTransitionKind { .. } => replace,
            add => {
                let sound = linked_cut(document, cut)
                    .filter(|cut| existing_transition(document, *cut).is_none())
                    .map(|cut| transition_command(document, cut, &kind));
                EditorCommand::Group(std::iter::once(add).chain(sound).collect())
            }
        };
        self.apply_actions(vec![EditorAction::Command(command)]);
    }
}

fn existing_transition(
    document: &Project,
    (outgoing, incoming): (ClipId, ClipId),
) -> Option<crate::model::ids::TransitionId> {
    document
        .transitions()
        .iter()
        .find(|item| item.outgoing() == outgoing && item.incoming() == incoming)
        .map(|item| item.id())
}

fn transition_command(
    document: &Project,
    cut: (ClipId, ClipId),
    kind: &TransitionKind,
) -> EditorCommand {
    if let Some(transition) = existing_transition(document, cut) {
        return EditorCommand::SetTransitionKind {
            transition,
            kind: kind.clone(),
        };
    }
    let (outgoing, incoming) = cut;
    // Переход не длиннее любого из двух клипов.
    let duration = [outgoing, incoming]
        .into_iter()
        .filter_map(|id| document.clip(id))
        .map(|clip| clip.duration())
        .fold(DEFAULT_TRANSITION_DURATION, Time::min);
    EditorCommand::AddTransition {
        outgoing,
        incoming,
        duration,
        kind: kind.clone(),
    }
}

/// Та же склейка у связанных клипов: у видео это склейка его звука.
fn linked_cut(
    document: &Project,
    (outgoing, incoming): (ClipId, ClipId),
) -> Option<(ClipId, ClipId)> {
    let partners = document.linked_partners(incoming);
    document
        .linked_partners(outgoing)
        .into_iter()
        .find_map(|left| {
            partners.iter().find_map(|right| {
                let cut = document.transition_boundary_for(left, *right).ok()?;
                // Склейка без зазора: иначе сводить нечего.
                (document.clip(cut.0)?.end() == document.clip(cut.1)?.start()).then_some(cut)
            })
        })
}
