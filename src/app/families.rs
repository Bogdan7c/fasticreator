//! Группы: собрать выделенное и распустить.

use super::EditorApp;
use crate::{
    editor::{EditorCommand, FamilyEdit},
    engine,
    model::{
        ids::ClipId,
        matte::Matte,
        project::{Clip, ClipOpError},
    },
    ui::notices,
};

impl EditorApp {
    pub(super) fn group_selection(&mut self) {
        let document = self.controller.document();
        let clips = self.state.selection().clips().to_vec();
        let at = document.shown_time(self.state.player.playhead());
        let Some(area) = engine::area_on_frame(document, &clips, at, self.controller.knowledge())
        else {
            return self
                .state
                .notify(notices::clip_error_text(ClipOpError::NothingToGroup));
        };
        self.apply_command(EditorCommand::Family(FamilyEdit::Group {
            clips,
            middle: area.center,
            at,
        }));
    }

    /// Открывает графику, если выделена она одна.
    pub(super) fn enter_selected_graphic(&mut self) {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let graphic = selected.filter(|clip| {
            clip.compound()
                .is_some_and(|compound| document.is_graphic(compound))
        });
        if let Some(clip) = graphic.map(Clip::id) {
            self.open_compound_clip(clip);
        }
    }

    pub(super) fn ungroup_selection(&mut self) {
        let document = self.controller.document();
        let at = document.shown_time(self.state.player.playhead());
        let selected = self.state.selection().clips().iter();
        let groups: Vec<ClipId> = selected
            .filter_map(|clip| document.clip(*clip))
            .filter(|clip| clip.is_group())
            .map(Clip::id)
            .collect();
        let commands: Vec<EditorCommand> = groups
            .into_iter()
            .map(|group| EditorCommand::Family(FamilyEdit::Ungroup { group, at }))
            .collect();
        match commands.is_empty() {
            true => self
                .state
                .notify(notices::clip_error_text(ClipOpError::GroupExpected)),
            false => self.apply_command(EditorCommand::Group(commands)),
        }
    }

    /// Кладёт клип под выделенным в его форму, а если он уже там — показывает оба как обычно.
    pub(super) fn toggle_mask_below(&mut self) {
        let document = self.controller.document();
        let source = document.sole_subject(self.state.selection().clips());
        let commands = source.map(|source| {
            let cut = document.cut_by(source.id());
            let released = cut.iter().map(|clip| (clip.id(), None));
            let below = document.clip_under(source.id()).filter(|_| cut.is_empty());
            let matte = below.map(|clip| {
                let matte = Matte::new(source.id(), source.usual_reading());
                (clip.id(), Some(matte))
            });
            let edits = released.chain(matte);
            edits
                .map(|(clip, matte)| EditorCommand::Family(FamilyEdit::SetMatte { clip, matte }))
                .collect::<Vec<_>>()
        });
        match commands.filter(|commands| !commands.is_empty()) {
            Some(commands) => self.apply_command(EditorCommand::Group(commands)),
            None => self.state.notify(notices::NOTHING_TO_MASK),
        }
    }
}
