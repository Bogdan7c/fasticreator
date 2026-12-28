//! Инструменты с окна: поставить клип, который звучит сам, и убрать выбранные ноты.
use super::EditorApp;
use crate::{
    editor::EditorCommand,
    model::{
        ids::TrackId,
        instrument::{Instrument, InstrumentKind},
        project::{
            InstrumentPlace, MediaPlace, NewPlay, NewTrackPlace, NoteEdit, PatternEdit, TrackKind,
        },
        sound_nodes::{self, Wakes},
        time::{Time, TimeRange},
    },
};
use property::Id;

impl EditorApp {
    /// Ставит инструмент клипом и выделяет его: сетка нот открывается под ним сама. `pointed` — дорожка, на которую
    /// показали; занятая или чужого вида не годится, и клип встаёт на новую.
    pub(super) fn place_instrument(&mut self, kind: Id, at: Time, pointed: Option<TrackId>) {
        let Some(node) = sound_nodes::instrument(kind.as_str()) else {
            return;
        };
        let start = at.max(Time::ZERO);
        let document = self.controller.document();
        // Ветер дует под всем монтажом, а мелодию начинают с короткой фразы.
        let montage = document.content_duration();
        let timeline = if sound_nodes::wakes(node) == Wakes::Itself && montage > start {
            TimeRange::assume(start, montage)
        } else {
            let settings = self.workspace.settings();
            settings.notes.new_clip_from(start, document.music())
        };
        let place = self.instrument_track(timeline, pointed);
        let spec = InstrumentPlace {
            instrument: Instrument::new(InstrumentKind::ours(kind.as_str())),
            timeline,
            place,
            plays: NewPlay::EMPTY,
        };
        let done = self.carry_out(EditorCommand::PlaceInstrument(Box::new(spec)));
        if let Some(done) = done {
            let placed = done.change().placed_clips();
            self.state.set_selection(&placed, false);
        }
    }

    fn instrument_track(&self, timeline: TimeRange, pointed: Option<TrackId>) -> MediaPlace {
        let mut tracks = self.controller.document().tracks().iter();
        let free = tracks.find(|track| {
            Some(track.id()) == pointed
                && track.kind() == TrackKind::Audio
                && !track.locked()
                && !track
                    .clips()
                    .iter()
                    .any(|clip| clip.timeline().intersects(timeline))
        });
        free.map_or(MediaPlace::NewTrack(NewTrackPlace::Bottom), |track| {
            MediaPlace::Track(track.id())
        })
    }

    /// Убирает ноты, выбранные в сетке. `false` — выбранных нет, и Delete относится к чему-то другому.
    pub(super) fn delete_selected_notes(&mut self) -> bool {
        let notes = self.state.timeline.notes.selected();
        let document = self.controller.document();
        let Some(pattern) = notes
            .first()
            .and_then(|note| document.pattern_of_note(*note))
        else {
            return false;
        };
        let removed = notes.iter().map(|note| NoteEdit::Remove(*note));
        let edit = PatternEdit::Notes(removed.collect());
        self.state.timeline.notes.clear_selection();
        self.apply_command(EditorCommand::EditPattern { pattern, edit });
        true
    }
}
