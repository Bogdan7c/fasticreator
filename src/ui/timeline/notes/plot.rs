//! Перевод между экраном и нотами: где на сетке стоит рука и куда встанет нота.
use super::rows::Rows;
use crate::{
    model::{
        pattern::Note,
        project::Placing,
        time::{Time, TimeRange},
    },
    timeline::{layout::TimelineFrame, view::TimelineView},
    workspace::NoteGrid,
};
use egui::Rect;
use sound::{Anchor, Beat, ProjectTime, TICKS_PER_SECOND};

/// Длина свободной ноты, пока её не вытянули. Не настройка: это лишь начало, длину тут же ведёт рука.
const FREE_LENGTH: ProjectTime = ProjectTime::from_ticks(TICKS_PER_SECOND / 4);
/// Короче свободная нота под рукой не становится: её было бы не взять.
const SHORTEST_FREE: ProjectTime = ProjectTime::from_ticks(TICKS_PER_SECOND / 50);

/// Сетка одного клипа на экране.
pub(super) struct Plot<'a> {
    pub placing: Placing<'a>,
    pub grid: NoteGrid,
    pub rows: Rows,
    /// Место нот на экране.
    pub area: Rect,
    /// Время, которое клип занимает на монтаже: мимо него нот не ставят.
    pub clip: TimeRange,
    pub frame: TimelineFrame,
    pub view: TimelineView,
}

fn floor_to(beat: Beat, step: Beat) -> Beat {
    Beat::from_places(beat.places().div_euclid(step.places()) * step.places())
}

fn nearest_to(beat: Beat, step: Beat) -> Beat {
    floor_to(Beat::from_places(beat.places() + step.places() / 2), step)
}

/// Опора, сдвинутая на столько долей или тиков, смотря на каких часах она стоит.
fn shifted(anchor: Anchor, by: Shift) -> Anchor {
    match anchor {
        Anchor::Beat(beat) => Anchor::Beat(Beat::from_places(beat.places() + by.places)),
        Anchor::Time(at) => Anchor::Time(ProjectTime::from_ticks(at.ticks() + by.ticks)),
    }
}

/// На сколько рука увела ноты: в долях для поставленных по сетке, в тиках для свободных.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Shift {
    places: i64,
    ticks: i64,
}

impl Plot<'_> {
    pub fn x_of(&self, at: Time) -> f32 {
        self.frame.screen_x(self.view, at)
    }

    pub fn time_at(&self, x: f32) -> Time {
        self.frame.time_at_screen_x(self.view, x)
    }

    /// Новая нота под рукой: начало клетки и её длина. `None` — здесь клипа нет или его паттерн ещё не начался.
    pub fn new_note(&self, at: Time, pitch: f32) -> Option<(i64, Note)> {
        if !self.clip.contains(at) {
            return None;
        }
        let (round, beat) = self.placing.beat_at(at);
        let (from, to) = match self.grid.step() {
            Some(step) => {
                let from = floor_to(beat, step);
                (Anchor::Beat(from), Anchor::Beat(from.plus(step)))
            }
            None => {
                let from = self.placing.time_in(round, at);
                let to = ProjectTime::from_ticks(from.ticks() + FREE_LENGTH.ticks());
                (Anchor::Time(from), Anchor::Time(to))
            }
        };
        let note = Note::new(from, to, pitch);
        note.is_playable().then_some((round, note))
    }

    /// Та же нота, вытянутая до `at`. Короче клетки она не становится.
    pub fn drawn_to(&self, note: &Note, round: i64, at: Time) -> Note {
        let mut drawn = note.clone();
        drawn.to = self.end_at(note.from, round, at);
        drawn
    }

    /// Конец ноты, которая началась в `from`, под рукой в момент `at`.
    fn end_at(&self, from: Anchor, round: i64, at: Time) -> Anchor {
        match from {
            Anchor::Beat(from) => {
                let beat = self.placing.beat_in(round, at);
                let step = self.grid.step();
                // Рука внутри клетки берёт её целиком.
                let end = step.map_or(beat, |step| {
                    floor_to(Beat::from_places(beat.places() + step.places() - 1), step)
                });
                let least = step.unwrap_or(NoteGrid::Sixteenth.step().unwrap_or(Beat::ZERO));
                Anchor::Beat(end.max(from.plus(least)))
            }
            Anchor::Time(from) => {
                let end = self.placing.time_in(round, at).ticks();
                let least = from.ticks() + SHORTEST_FREE.ticks();
                Anchor::Time(ProjectTime::from_ticks(end.max(least)))
            }
        }
    }

    /// На сколько рука увела то, за что взялась. Край `held` садится на сетку, остальные едут на столько же; раньше начала
    /// паттерна не уходит ни одна из `starts`.
    pub fn shift(
        &self,
        round: i64,
        held: Anchor,
        (pressed, now): (Time, Time),
        starts: impl Iterator<Item = Anchor>,
    ) -> Shift {
        let beats = |at| self.placing.beat_in(round, at).places();
        let ticks = |at| self.placing.time_in(round, at).ticks();
        let mut shift = Shift {
            places: beats(now) - beats(pressed),
            ticks: ticks(now) - ticks(pressed),
        };
        if let (Anchor::Beat(held), Some(step)) = (held, self.grid.step()) {
            let wanted = Beat::from_places(held.places() + shift.places);
            // Нота, стоявшая мимо сетки, сдвигается к ней, только когда рука ушла достаточно далеко.
            let is_still = shift.places.abs() * 2 < step.places();
            shift.places = if is_still {
                0
            } else {
                nearest_to(wanted, step).places() - held.places()
            };
        }
        for start in starts {
            match start {
                Anchor::Beat(beat) => shift.places = shift.places.max(-beat.places()),
                Anchor::Time(at) => shift.ticks = shift.ticks.max(-at.ticks()),
            }
        }
        shift
    }

    pub fn moved(note: &Note, by: Shift) -> (Anchor, Anchor) {
        (shifted(note.from, by), shifted(note.to, by))
    }

    /// Конец ноты, вытянутой на столько же, на сколько рука увела край той, за которую взялась.
    pub fn stretched(&self, note: &Note, by: Shift) -> Anchor {
        let to = shifted(note.to, by);
        match (note.from, to) {
            (Anchor::Beat(from), Anchor::Beat(to)) => {
                let least = NoteGrid::Sixteenth.step().unwrap_or(Beat::ZERO);
                Anchor::Beat(to.max(from.plus(least)))
            }
            (Anchor::Time(from), Anchor::Time(to)) => {
                let least = from.ticks() + SHORTEST_FREE.ticks();
                Anchor::Time(ProjectTime::from_ticks(to.ticks().max(least)))
            }
            // Края на разных часах: какой позже, решает темп, и проверит это документ.
            _ => to,
        }
    }
}
