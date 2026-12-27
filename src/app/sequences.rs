//! Переходы между монтажами проекта: войти в составной клип, вернуться, пойти за отменой.

use super::EditorApp;
use crate::editor::{CompoundEdit, DocumentRevision, EditorCommand, EnterError};
use crate::engine;
use crate::model::ids::{ClipId, CompoundId};
use crate::model::media::MediaKind;
use crate::model::project::{Clip, ClipOpError, SequenceId};
use crate::model::time::Time;
use crate::state::player::TransportAction;
use crate::state::sequence::SequencePlace;
use crate::ui::notices;
use property::Id;

const NOTHING_SHARED: &str = "This compound clip already has its own content.";

impl EditorApp {
    /// Открывает составной клип, который стоит в открытом монтаже. Курсор остаётся на той же
    /// картинке, если она внутри клипа.
    pub(super) fn open_compound_clip(&mut self, clip: ClipId) {
        let Some(opened) = self.controller.document().clip(clip) else {
            return;
        };
        let Some(compound) = opened.compound() else {
            self.state
                .notify(notices::clip_error_text(ClipOpError::CompoundExpected));
            return;
        };
        let playhead = self.state.player.playhead();
        let shown = opened.timeline().contains(playhead);
        // Внутри открыт тот вид, который эта копия и показывает.
        let look = opened.look_at(playhead.clamp(opened.start(), opened.end()));
        let playhead = shown.then(|| self.controller.document().shared_moment(opened, playhead));
        self.go_to_sequence(SequenceId::Compound(compound), Some(clip), playhead);
        if self.controller.document().open_sequence() == SequenceId::Compound(compound) {
            self.wear_look(look);
        }
    }

    /// Открывает выделенный составной клип. Картинка и её звук ведут в одно место, но входим
    /// через картинку: внутри отмечен кусок, который показывает именно она.
    pub(super) fn open_selected_compound(&mut self) {
        let document = self.controller.document();
        let selected = self.state.selection().clips().iter().rev();
        let compound = selected
            .filter_map(|clip| document.clip(*clip))
            .filter(|clip| clip.compound().is_some())
            // При равенстве `min_by_key` берёт первый, то есть выделенный последним.
            .min_by_key(|clip| match clip.stream() {
                MediaKind::Video => 0,
                MediaKind::Audio => 1,
            })
            .map(Clip::id);
        match compound {
            Some(clip) => self.open_compound_clip(clip),
            None => self
                .state
                .notify(notices::clip_error_text(ClipOpError::CompoundExpected)),
        }
    }

    pub(super) fn open_library_compound(&mut self, compound: CompoundId) {
        self.go_to_sequence(SequenceId::Compound(compound), None, None);
    }

    pub(super) fn compound_selection(&mut self) {
        let document = self.controller.document();
        let clips = self.state.selection().clips().to_vec();
        let at = document.shown_time(self.state.player.playhead());
        let edit = CompoundEdit::Fold {
            center: engine::area_on_frame(document, &clips, at, self.controller.knowledge())
                .map(|area| area.center),
            clips,
            links: self.link_policy(),
        };
        self.apply_command(EditorCommand::Compound(edit));
    }

    pub(super) fn break_apart_selection(&mut self) {
        let clips = self.selected_compounds();
        if clips.is_empty() {
            return self
                .state
                .notify(notices::clip_error_text(ClipOpError::CompoundExpected));
        }
        let edit = CompoundEdit::BreakApart {
            clips,
            links: self.link_policy(),
        };
        self.apply_command(EditorCommand::Compound(edit));
    }

    /// Отделяет выделенные составные клипы от остальных копий.
    pub(super) fn make_selection_independent(&mut self) {
        let document = self.controller.document();
        let mut detached = Vec::new();
        let mut shared = Vec::new();
        for clip in self.selected_compounds() {
            // Картинка и её звук отделяются вместе: второй раз трогать пару нельзя.
            if detached.contains(&clip) || !document.shares_compound(clip) {
                continue;
            }
            detached.extend(document.linked_partners(clip));
            shared.push(EditorCommand::Compound(CompoundEdit::MakeIndependent {
                clip,
            }));
        }
        if shared.is_empty() {
            return self.state.notify(NOTHING_SHARED);
        }
        self.apply_command(EditorCommand::Group(shared));
    }

    fn selected_compounds(&self) -> Vec<ClipId> {
        let document = self.controller.document();
        let selected = self.state.selection().clips().iter().copied();
        selected
            .filter(|clip| {
                let found = document.clip(*clip);
                found.is_some_and(|clip| clip.compound().is_some())
            })
            .collect()
    }

    /// Открывает другой вид открытой графики. Выделение и курсор остаются на месте.
    pub(super) fn wear_look(&mut self, look: Option<Id>) {
        let worn = self.controller.wear_look(look);
        self.see_differently(worn);
    }

    /// Показывает монтаж в другом формате кадра. Выделение и курсор остаются на месте.
    pub(super) fn wear_format(&mut self, format: Option<Id>) {
        let worn = self.controller.wear_format(format);
        self.see_differently(worn);
    }

    fn see_differently(&mut self, worn: Result<DocumentRevision, EnterError>) {
        if worn.is_err() {
            self.state.notify("Finish the current change first.");
            return;
        }
        // Клип мог быть прежде другим: инструменты открывали его.
        self.state.mask_tool.close();
        self.state.pin_tool.close();
        self.state.color_hand.put_away();
        self.state.title_tool = Default::default();
        self.preview = None;
    }

    /// Возвращается на уровень выше.
    pub(super) fn close_compound(&mut self) {
        if let Some(parent) = self.state.sequences.parent() {
            self.open_sequence(parent);
        }
    }

    pub(super) fn open_sequence(&mut self, sequence: SequenceId) {
        self.go_to_sequence(sequence, None, None);
    }

    fn go_to_sequence(
        &mut self,
        sequence: SequenceId,
        through: Option<ClipId>,
        playhead: Option<Time>,
    ) {
        if sequence == self.controller.document().open_sequence() {
            return;
        }
        // Дубль принадлежит монтажу, под который говорили.
        self.keep_voice_take_now();
        self.finish_open_crop();
        let left = self.state.sequences.current();
        match self.controller.enter_sequence(sequence) {
            Ok(_) => {}
            Err(EnterError::GestureOpen) => {
                return self.state.notify("Finish the current change first.");
            }
            Err(EnterError::Compound(error)) => {
                return self.state.notify(notices::compound_error_text(error));
            }
        }
        if let (Some(clip), SequenceId::Compound(compound)) = (through, sequence) {
            self.state.sequences.enter_through(clip, compound);
        }
        self.state.sequences.follow(self.controller.document());
        self.show_sequence_from(left, playhead);
    }

    /// Интерфейс идёт за документом: отмена могла перейти в другой монтаж.
    pub(super) fn follow_sequence(&mut self) {
        let left = self.state.sequences.current();
        self.state.sequences.follow(self.controller.document());
        if self.state.sequences.current() != left {
            self.show_sequence_from(left, None);
        }
    }

    /// Запоминает, каким оставили монтаж `left`, и показывает открытый таким, каким его
    /// оставляли в прошлый раз. `playhead` важнее запомненного места курсора.
    fn show_sequence_from(&mut self, left: SequenceId, playhead: Option<Time>) {
        let place = SequencePlace {
            timeline: self.state.timeline.place(),
            playhead: self.state.player.playhead(),
        };
        self.state.sequences.remember(left, place);
        // Выделение, инструменты и начатые движения относятся к клипам прежнего монтажа.
        self.state.canvas.reset();
        self.state.mask_tool.close();
        self.state.pin_tool.close();
        self.state.color_hand.put_away();
        self.state.track_tool.close();
        self.state.title_tool = Default::default();
        self.state.timeline.cancel_interaction();
        self.state.timeline.keys.clear_selection();
        self.state.timeline.clear_snap_guide();
        self.state.marker.cancel_interaction();
        self.state.marker.retain(|_| false);
        self.state.clear_selection();
        self.preview = None;

        let known = self.state.sequences.place(self.state.sequences.current());
        let timeline = known.map(|place| place.timeline).unwrap_or_default();
        self.state.timeline.return_to(timeline);
        let playhead = playhead
            .or(known.map(|place| place.playhead))
            .unwrap_or(Time::ZERO);
        if self.state.player.is_playing() {
            self.apply_transport_action(TransportAction::TogglePlayback);
        }
        self.apply_transport_action(TransportAction::Seek(playhead));
    }
}
