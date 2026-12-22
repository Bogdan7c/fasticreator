//! Титры, эффекты и переходы из библиотеки: выбирает клип и отправляет команду документу.

use super::EditorApp;
use super::file_dialogs::FilePurpose;
use crate::editor::{EditorAction, EditorCommand};
use crate::engine::check_lut_file;
use crate::library::{CreativeEntry, DEFAULT_TEXT_DURATION, DEFAULT_TRANSITION_DURATION};
use crate::model::creative::{EffectKind, TransitionKind};
use crate::model::effects::{EffectSettings, EffectTarget};
use crate::model::ids::ClipId;
use crate::model::project::{ClipSpec, Project};
use crate::model::time::{Time, TimeRange};
use crate::ui::notices;
use crate::ui::timeline::CreativeDrop;

impl EditorApp {
    /// Новый текст появляется под курсором.
    pub(super) fn create_title(&mut self) {
        self.create_text(CreativeEntry::Title, self.state.player.playhead());
    }

    pub(super) fn create_subtitle(&mut self) {
        self.create_text(CreativeEntry::Subtitle, self.state.player.playhead());
    }

    fn create_text(&mut self, entry: CreativeEntry, at: Time) {
        let start = at.max(Time::ZERO);
        let end = start.ticks().saturating_add(DEFAULT_TEXT_DURATION.ticks());
        let range = TimeRange::assume(start, Time::from_ticks(end));
        let spec = match entry {
            CreativeEntry::Subtitle => ClipSpec::subtitle("Subtitle", "Subtitle", range),
            _ => ClipSpec::text("Title", "Title", range),
        };
        let frame = self.controller.document().settings().frame_size();
        self.insert_text(spec.with_text_fitted_to(frame));
    }

    /// Плитку отпустили на дорожках: те же правки, что и по щелчку, но место назвал указатель.
    pub(super) fn apply_creative_drop(&mut self, drop: CreativeDrop) {
        match drop {
            CreativeDrop::Text { entry, at } => self.create_text(entry, at),
            CreativeDrop::OnClip { entry, clip, at } => match entry {
                CreativeEntry::Effect(effect) => {
                    let kind = EffectKind::BuiltIn(EffectSettings::new(effect));
                    self.add_effect(&[clip], kind);
                }
                CreativeEntry::LutFile => self.ask_for_file(FilePurpose::Lut(vec![clip])),
                CreativeEntry::Transition(kind) => {
                    self.add_transition(&[clip], at, TransitionKind::BuiltIn(kind));
                }
                CreativeEntry::Title | CreativeEntry::Subtitle => self.create_text(entry, at),
            },
            CreativeDrop::Missed => self.state.notify("Drop it on a clip."),
        }
    }

    fn insert_text(&mut self, spec: ClipSpec) {
        self.apply_actions(vec![EditorAction::Command(EditorCommand::ConnectClip {
            spec,
        })]);
    }

    pub(super) fn add_effect_to_selection(&mut self, kind: EffectKind) {
        let selected = self.state.selection().clips().to_vec();
        self.add_effect(&selected, kind);
    }

    /// Назначает эффект первому подходящему из клипов или связанному с ним звуку.
    fn add_effect(&mut self, selected: &[ClipId], kind: EffectKind) {
        let target = kind.target().unwrap_or(EffectTarget::Picture);
        let Some(clip) = self.controller.document().effect_receiver(selected, target) else {
            self.state.notify(match (selected.is_empty(), target) {
                (true, _) => "Select a clip first.",
                (false, EffectTarget::Picture) => "This clip has no picture.",
                (false, EffectTarget::Sound) => "This clip has no sound.",
            });
            return;
        };
        let last_effect = |app: &Self| {
            let clip = app.controller.document().clip(clip)?;
            Some(clip.effects().instances().last()?.id())
        };
        let before = last_effect(self);
        self.apply_actions(vec![EditorAction::Command(EditorCommand::AddClipEffect {
            clip,
            kind,
        })]);
        // На запертой дорожке эффект не появился, и показывать нечего.
        if let Some(added) = last_effect(self).filter(|added| Some(*added) != before) {
            self.state.reveal_effect(added);
        }
    }

    pub(super) fn add_lut_to_selection(&mut self) {
        let selected = self.state.selection().clips().to_vec();
        self.ask_for_file(FilePurpose::Lut(selected));
    }

    pub(super) fn add_lut(&mut self, clips: &[ClipId], file: std::path::PathBuf) {
        if let Err(error) = check_lut_file(&file) {
            eprintln!("LUT: {error}");
            self.state.notify(notices::lut_error_text(&error));
            return;
        }
        self.add_effect(clips, EffectKind::Lut { file });
    }

    pub(super) fn add_transition_to_selection(&mut self, kind: TransitionKind) {
        // Выделен сам переход: плитка меняет его вид, а не ищет другую склейку.
        if let Some(transition) = self.state.selection().transition() {
            let command = EditorCommand::SetTransitionKind { transition, kind };
            self.apply_actions(vec![EditorAction::Command(command)]);
            return;
        }
        let selected = self.state.selection().clips().to_vec();
        self.add_transition(&selected, self.state.player.playhead(), kind);
    }

    /// Ставит переход на склейку клипа, ближайшую к `near`. Повторный выбор меняет вид
    /// перехода, а связанный звук двух клипов сводится той же длительностью.
    fn add_transition(&mut self, clips: &[ClipId], near: Time, kind: TransitionKind) {
        let document = self.controller.document();
        let cut = match document.transition_cut(clips, near) {
            Ok(cut) => cut,
            Err(error) => {
                self.state.notify(notices::clip_error_text(error));
                return;
            }
        };
        let command = match transition_command(document, cut, &kind) {
            replace @ EditorCommand::SetTransitionKind { .. } => replace,
            add => {
                let sound = document
                    .linked_cut(cut)
                    .filter(|cut| existing_transition(document, *cut).is_none())
                    .map(|cut| transition_command(document, cut, &kind));
                EditorCommand::Group(std::iter::once(add).chain(sound).collect())
            }
        };
        self.apply_actions(vec![EditorAction::Command(command)]);
        // Поставленный переход сразу выделен: его длина и вид — в инспекторе.
        if let Some(added) = existing_transition(self.controller.document(), cut) {
            self.state.select_transition(added);
        }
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
