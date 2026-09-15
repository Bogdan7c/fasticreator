//! Маршрут creative-library намерений к document commands.
//!
//! Левая панель не знает, где лежат выбранные клипы и как выдаются IDs. Этот app-layer
//! определяет начальный диапазон нового текста, читает selection и отправляет исключительно
//! `EditorAction::Command`; history, Save/Open и проверки остаются у `EditorController`.

use crate::editor::{EditorAction, EditorCommand};
use crate::library::{DEFAULT_TEXT_DURATION, DEFAULT_TRANSITION_DURATION};
use crate::model::creative::{EffectKind, TransitionKind};
use crate::model::project::ClipSpec;
use crate::model::time::{Time, TimeRange};
use crate::ui::notices;

use super::EditorApp;

impl EditorApp {
    pub(super) fn create_manual_text(&mut self) {
        self.insert_creative_text(CreativeTextKind::ManualTitle);
    }

    pub(super) fn create_manual_subtitle(&mut self) {
        self.insert_creative_text(CreativeTextKind::ManualSubtitle);
    }

    pub(super) fn create_auto_caption_mock(&mut self) {
        self.insert_creative_text(CreativeTextKind::AutoCaptionMock);
    }

    pub(super) fn add_selected_clip_effect(&mut self, kind: EffectKind) {
        let Some(clip) = self.state.selection().primary() else {
            self.state
                .notify("Select one visual clip before adding an effect.");
            return;
        };
        self.apply_actions(vec![EditorAction::Command(EditorCommand::AddClipEffect {
            clip,
            kind,
        })]);
    }

    pub(super) fn add_selected_boundary_transition(&mut self, kind: TransitionKind) {
        let selected = self.state.selection().clips();
        if selected.len() != 2 {
            self.state
                .notify("Select exactly two adjacent clips for a transition.");
            return;
        }
        let (outgoing, incoming) = match self
            .controller
            .document()
            .transition_boundary_for(selected[0], selected[1])
        {
            Ok(boundary) => boundary,
            Err(error) => {
                self.state.notify(notices::clip_error_text(error));
                return;
            }
        };
        self.apply_actions(vec![EditorAction::Command(EditorCommand::AddTransition {
            outgoing,
            incoming,
            duration: DEFAULT_TRANSITION_DURATION,
            kind,
        })]);
    }

    fn insert_creative_text(&mut self, kind: CreativeTextKind) {
        // PlayerState уже держит единственный requested playhead; текст появляется ровно там.
        let start = self.state.player.playhead.max(Time::ZERO);
        let end = Time::from_ticks(start.ticks().saturating_add(DEFAULT_TEXT_DURATION.ticks()));
        let timeline = TimeRange::assume(start, end);
        let spec = match kind {
            CreativeTextKind::ManualTitle => ClipSpec::text("Title", "Edit this title", timeline),
            CreativeTextKind::ManualSubtitle => {
                ClipSpec::subtitle("Subtitle", "Edit this subtitle", timeline)
            }
            CreativeTextKind::AutoCaptionMock => ClipSpec::auto_caption_mock(
                "Auto caption (mock)",
                "[Synthetic auto-caption — review before export]",
                timeline,
            ),
        };
        self.apply_actions(vec![EditorAction::Command(
            EditorCommand::InsertClipOnNewTrack { spec, below: None },
        )]);
    }
}

#[derive(Debug, Clone, Copy)]
enum CreativeTextKind {
    ManualTitle,
    ManualSubtitle,
    AutoCaptionMock,
}
