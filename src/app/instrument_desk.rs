//! Инструменты с окна: поставить клип, который звучит сам, и правка выбранных нот с клавиатуры.
use super::EditorApp;
use crate::{
    editor::{DocumentChange, EditorCommand},
    model::{
        ids::{InstrumentId, NoteId, TrackId},
        instrument::{Instrument, InstrumentKind},
        pattern::{Note, Pattern},
        project::{
            InstrumentPlace, MediaPlace, NewPlay, NewTrackPlace, NoteChange, NoteEdit, PatternEdit,
            TrackKind,
        },
        sound_nodes::{self, Wakes},
        time::{Time, TimeRange},
    },
    state::last_choice::LastChoice,
    timeline::note_rows::step_from,
    ui::editor_request::{EditPoint, EditorActionRequest},
    workspace::{NoteGrid, PanelId},
};
use property::Id;
use sound::{Anchor, Beat, ProjectTime};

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

    /// Сетка свёрнута или не поместилась, спрятан таймлайн, вместо него таблица — выбранных нот не видно, и клавиши не о них.
    fn shows_notes(&self) -> bool {
        self.state.timeline.notes.is_drawn
            && self.workspace.memory().panel_visible(PanelId::Timeline)
            && self.state.tables.open_table().is_none()
    }

    /// Ноты выбраны — и клавиши правки относятся к ним, а не к клипу под сеткой. `false` — эта клавиша не про них.
    pub(super) fn edit_selected_notes(&mut self, action: EditorActionRequest) -> bool {
        // После нот выбрали что-то ещё: клавиши уже о нём.
        if self.state.last_choice() != LastChoice::Notes || !self.shows_notes() {
            return false;
        }
        let selected = self.state.timeline.notes.selected();
        let document = self.controller.document();
        let Some(pattern) = selected
            .first()
            .and_then(|note| document.pattern_of_note(*note))
        else {
            return false;
        };
        let Some(known) = document.patterns().get(pattern) else {
            return false;
        };
        let held: Vec<(InstrumentId, NoteId, Note)> = selected
            .iter()
            .filter_map(|id| {
                let (instrument, note) = known.note(*id)?;
                Some((instrument, *id, note.clone()))
            })
            .collect();
        let edits = match action {
            EditorActionRequest::DeleteSelection | EditorActionRequest::RippleDeleteSelection => {
                let removed = held.iter().map(|(_, id, _)| NoteEdit::Remove(*id));
                removed.collect()
            }
            EditorActionRequest::SelectAllClips => {
                let every = known.notes().map(|(_, id, _)| id).collect();
                self.state.choose_notes(every);
                return true;
            }
            EditorActionRequest::DuplicateSelection => self.repeated(&held),
            // Стрелки шагают по сетке, с Shift — по тактам, вверх и вниз — по строкам лада.
            EditorActionRequest::StepFrames(frames) => self.shifted(&held, frames),
            EditorActionRequest::GoToEdit(point) => {
                let steps = match point {
                    EditPoint::Previous => 1,
                    EditPoint::Next => -1,
                };
                self.raised(known, &held, steps)
            }
            _ => return false,
        };
        let edit = PatternEdit::Notes(edits);
        let done = self.carry_out(EditorCommand::EditPattern { pattern, edit });
        // Копии выбраны вместо оригиналов: их тут же ведут дальше или копируют ещё раз.
        if let Some(DocumentChange::PatternChanged { added }) =
            done.as_ref().map(|done| done.change())
            && !added.is_empty()
        {
            self.state.choose_notes(added.clone());
        }
        true
    }

    /// Те же ноты следом за выбранными. Фраза длиннее доли повторяется с целой доли: иначе повтор сбивал бы ритм. Короткий
    /// удар повторяется по шагу сетки.
    fn repeated(&self, held: &[(InstrumentId, NoteId, Note)]) -> Vec<NoteEdit> {
        let step = self.note_step().places();
        let beats = |edge: fn(&Note) -> Anchor| {
            held.iter()
                .filter_map(move |(_, _, note)| match edge(note) {
                    Anchor::Beat(beat) => Some(beat.places()),
                    Anchor::Time(_) => None,
                })
        };
        let times = |edge: fn(&Note) -> Anchor| {
            held.iter()
                .filter_map(move |(_, _, note)| match edge(note) {
                    Anchor::Time(at) => Some(at.ticks()),
                    Anchor::Beat(_) => None,
                })
        };
        let length = |first: Option<i64>, last: Option<i64>| {
            first.zip(last).map_or(0, |(first, last)| last - first)
        };
        let places = length(beats(|note| note.from).min(), beats(|note| note.to).max());
        let quarter = Beat::new(1, 0, 1).places();
        let whole = if places > quarter {
            quarter.max(step)
        } else {
            step
        };
        let places = (places + whole - 1).div_euclid(whole) * whole;
        let ticks = length(times(|note| note.from).min(), times(|note| note.to).max());
        let copies = held.iter().map(|(instrument, _, note)| NoteEdit::Add {
            instrument: Some(*instrument),
            note: Note {
                from: moved(note.from, places, ticks),
                to: moved(note.to, places, ticks),
                ..note.clone()
            },
        });
        copies.collect()
    }

    fn shifted(&self, held: &[(InstrumentId, NoteId, Note)], frames: i32) -> Vec<NoteEdit> {
        let document = self.controller.document();
        let step = if frames.abs() > 1 {
            document.music().meter().bar()
        } else {
            self.note_step()
        };
        let sign = i64::from(frames.signum());
        // Свободная нота за темпом не едет, и шагает она на кадр монтажа.
        let frame = document.settings().frame_rate().frame_duration().ticks();
        let mut places = sign * step.places();
        let mut ticks = i64::from(frames) * frame;
        // Раньше начала паттерна не уходит ни одна: все останавливаются вместе.
        for (_, _, note) in held {
            match note.from {
                Anchor::Beat(beat) => places = places.max(-beat.places()),
                Anchor::Time(at) => ticks = ticks.max(-at.ticks()),
            }
        }
        let changed = held.iter().map(|(_, id, note)| NoteEdit::Change {
            note: *id,
            change: NoteChange {
                from: Some(moved(note.from, places, ticks)),
                to: Some(moved(note.to, places, ticks)),
                ..NoteChange::default()
            },
        });
        changed.collect()
    }

    fn raised(
        &self,
        pattern: &Pattern,
        held: &[(InstrumentId, NoteId, Note)],
        steps: i32,
    ) -> Vec<NoteEdit> {
        let key = self.controller.document().music().key;
        let grid = (key, self.state.timeline.notes.choices.every_note);
        // Строки те же, что в сетке: ноты мимо лада стоят и на ней.
        let taken = pattern.notes();
        let taken: Vec<i32> = taken
            .map(|(_, _, note)| note.pitch.round() as i32)
            .collect();
        let changed = held.iter().map(|(_, id, note)| NoteEdit::Change {
            note: *id,
            change: NoteChange {
                pitch: Some(step_from(grid, &taken, note.pitch, steps)),
                ..NoteChange::default()
            },
        });
        changed.collect()
    }

    /// Шаг сетки. На свободной сетке ноты, стоящие в долях, шагают на самую мелкую из них.
    fn note_step(&self) -> Beat {
        let grid = self.state.timeline.notes.choices.grid;
        let finest = NoteGrid::Sixteenth.step();
        grid.step().or(finest).unwrap_or(Beat::new(1, 0, 1))
    }
}

const fn moved(anchor: Anchor, places: i64, ticks: i64) -> Anchor {
    match anchor {
        Anchor::Beat(beat) => Anchor::Beat(Beat::from_places(beat.places() + places)),
        Anchor::Time(at) => Anchor::Time(ProjectTime::from_ticks(at.ticks() + ticks)),
    }
}
