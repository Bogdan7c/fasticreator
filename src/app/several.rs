//! Правка на все выделенные клипы: кому нельзя — пропускают, остальные получают, человеку сказано сколько и почему.
//!
//! Кому достанется, решает документ (`model/project/receivers.rs`); здесь только отправляют правку тем, кого он назвал.
use super::EditorApp;
use crate::{
    editor::{EditorCommand, PhysicsEdit},
    model::{
        ids::ClipId,
        motion::MotionKind,
        physics::PhysicsRole,
        project::{MotionEdit, Receivers},
    },
    ui::{inspector::SpreadRequest, notices},
};
use std::collections::HashSet;

impl EditorApp {
    /// Отправляет `command` получателям. Пока речь об одном клипе, он идёт как был: замку откажет само ядро своими словами.
    pub(super) fn send_to_receivers(
        &mut self,
        receivers: &Receivers,
        selected: Vec<ClipId>,
        command: impl FnOnce(Vec<ClipId>) -> EditorCommand,
    ) {
        if !receivers.is_several() {
            self.apply_command(command(selected));
            return;
        }
        // Получать некому: правки нет, а причину говорят.
        let is_done = !receivers.clips.is_empty()
            && self.changed_by(command(receivers.clips.clone())).is_some();
        if (is_done || receivers.clips.is_empty())
            && let Some(text) = notices::skipped_text(receivers.got, &receivers.skipped)
        {
            self.state.notify(text);
        }
    }

    /// Плитка меню Animate: одна запись истории на всех получателей.
    pub(super) fn follow_spread(&mut self, request: SpreadRequest) {
        match request {
            SpreadRequest::Motion(wanted) => self.spread_motion(wanted),
            SpreadRequest::Physics { role, edits } => self.spread_physics(role, edits),
        }
    }

    fn spread_motion(&mut self, wanted: Vec<(ClipId, MotionKind)>) {
        let selected = self.state.selection().clips();
        let document = self.controller.document();
        let lost = self.save.unresolved_sources();
        let receivers = document.motion_receivers(selected, &wanted, lost);
        let asked = wanted.iter().map(|(clip, _)| *clip).collect();
        self.send_to_receivers(&receivers, asked, |clips| {
            let clips: HashSet<_> = clips.into_iter().collect();
            let parts = wanted.into_iter().filter(|(clip, _)| clips.contains(clip));
            let parts = parts.map(|(clip, kind)| EditorCommand::EditClipMotion {
                clip,
                edit: MotionEdit::Add(kind),
            });
            EditorCommand::Group(parts.collect())
        });
    }

    fn spread_physics(&mut self, role: PhysicsRole, edits: Vec<(ClipId, PhysicsEdit)>) {
        let selected = self.state.selection().clips();
        let document = self.controller.document();
        let lost = self.save.unresolved_sources();
        let receivers = document.body_receivers(selected, role, lost);
        let asked = edits.iter().map(|(clip, _)| *clip).collect();
        self.send_to_receivers(&receivers, asked, |clips| {
            let clips: HashSet<_> = clips.into_iter().collect();
            let parts = edits.into_iter().filter(|(clip, _)| clips.contains(clip));
            let parts = parts.map(|(clip, edit)| EditorCommand::EditPhysics { clip, edit });
            EditorCommand::Group(parts.collect())
        });
    }
}

#[cfg(test)]
#[path = "several_tests.rs"]
mod tests;
