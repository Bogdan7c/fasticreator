//! Когда ноты клипа звучат на монтаже: по этим местам и играет движок, и рисует таймлайн.
//!
//! Начало паттерна стоит там, где у клипа кончился бы материал слева, — в [`Performance::ORIGIN`]. Доли такта считают от него по
//! темпу проекта, поэтому смена темпа двигает ноты, поставленные по сетке, а клип и свободные ноты стоят. Скорость клипа
//! меняет только места: ноты идут чаще или реже, а звучит каждая как обычно. Обратный ход играет их от последней к первой, и
//! каждая по-прежнему звучит вперёд.
use super::{Clip, Project};
use crate::model::{
    ids::NoteId,
    pattern::{Note, Pattern},
    performance::{Performance, Repeats},
    project::ClipMotion,
    time::{Time, TimeRange},
};
use sound::{Anchor, Beat, ProjectTime, TempoMap};
use std::sync::Arc;

/// Нота клипа на часах монтажа. Длиннее клипа она не бывает.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayedNote {
    pub note: NoteId,
    /// Который это круг паттерна. Слева от его начала счёт идёт назад.
    pub round: i64,
    pub timeline: TimeRange,
    /// Началась ли она раньше окна клипа: здесь слышно только продолжение.
    pub is_held_over: bool,
    /// Держали бы её и дальше, если бы клип не кончился.
    pub goes_on: bool,
}

/// Больше нот один клип не играет: минутный круг из тысяч нот такого не достигает, а круг в сотую долю секунды на часовом
/// клипе занял бы всю память. Это предел памяти, а не вкуса, поэтому настройки у него нет.
const MOST_PLAYED: usize = 1_000_000;

/// Шкала паттерна, разложенная по монтажу для одного клипа.
#[derive(Debug)]
pub struct Placing<'a> {
    clip: &'a Clip,
    map: TempoMap,
    pattern: Arc<Pattern>,
    repeats: Repeats,
    /// Момент монтажа, с которого началась бы первая доля, и её место в песне.
    origin: ProjectTime,
    beat: Beat,
}

impl Project {
    /// Как ноты клипа ложатся на монтаж. `None` — нот он не играет.
    pub fn placing<'a>(&self, clip: &'a Clip) -> Option<Placing<'a>> {
        let (pattern, repeats) = clip.performance()?.pattern()?;
        let pattern = Arc::clone(self.patterns().get(pattern)?);
        let map = self.music().map();
        let origin = sound_time(clip.timeline_time_of(Performance::ORIGIN));
        Some(Placing {
            clip,
            beat: map.beat_at(origin),
            map,
            pattern,
            repeats,
            origin,
        })
    }

    /// Ноты клипа по порядку звучания. Чего в его окне не слышно, того здесь нет.
    pub fn played_notes(&self, clip: &Clip) -> Vec<PlayedNote> {
        self.placing(clip)
            .map_or_else(Vec::new, |placing| placing.played())
    }
}

const fn sound_time(at: Time) -> ProjectTime {
    ProjectTime::from_ticks(at.ticks())
}

impl Placing<'_> {
    pub fn pattern(&self) -> &Pattern {
        &self.pattern
    }

    /// Начало круга `round`: момент на шкале монтажа, будь у клипа обычная скорость, и доля песни.
    fn round_start(&self, round: i64) -> (ProjectTime, Beat) {
        match self.pattern.length {
            Anchor::Beat(length) => {
                let places = length.places().saturating_mul(round);
                let beat = self.beat.plus(Beat::from_places(places));
                (self.map.time_of(beat), beat)
            }
            Anchor::Time(length) => {
                let passed = length.ticks().saturating_mul(round);
                let at = ProjectTime::from_ticks(self.origin.ticks().saturating_add(passed));
                (at, self.map.beat_at(at))
            }
        }
    }

    /// Место на шкале материала клипа.
    fn material_at(&self, (start, beat): (ProjectTime, Beat), anchor: Anchor) -> Time {
        let at = match anchor {
            Anchor::Time(offset) => start.ticks().saturating_add(offset.ticks()),
            Anchor::Beat(offset) => self.map.time_of(beat.plus(offset)).ticks(),
        };
        let passed = at.saturating_sub(self.origin.ticks());
        Time::from_ticks(Performance::ORIGIN.ticks().saturating_add(passed))
    }

    /// Момент монтажа, на который приходится это место круга `round`.
    pub fn moment_of(&self, round: i64, anchor: Anchor) -> Time {
        let material = self.material_at(self.round_start(round), anchor);
        self.clip.timeline_time_of(material)
    }

    /// Место в круге для момента монтажа: сюда встала бы нота, поставленная рукой. Доли такта.
    pub fn beat_at(&self, at: Time) -> (i64, Beat) {
        let round = self.round_at(self.scale_at(at));
        (round, self.beat_in(round, at))
    }

    /// Место в круге `round`, каким бы кругом момент ни был: рука уводит ноту и за его край. Доли такта.
    pub fn beat_in(&self, round: i64, at: Time) -> Beat {
        let (_, beat) = self.round_start(round);
        Beat::from_places(self.map.beat_at(self.scale_at(at)).places() - beat.places())
    }

    /// То же место на часах: сюда встала бы нота, которой сетка не нужна.
    pub fn time_in(&self, round: i64, at: Time) -> ProjectTime {
        let (start, _) = self.round_start(round);
        ProjectTime::from_ticks(self.scale_at(at).ticks() - start.ticks())
    }

    /// Где круг `round` кончается. `None` — паттерн звучит один раз, и конца у него нет.
    pub fn round_length(&self, round: i64) -> Option<Beat> {
        let ends = self.repeats == Repeats::Round;
        let (_, start) = self.round_start(round);
        let (_, next) = self.round_start(round.saturating_add(1));
        ends.then(|| Beat::from_places(next.places() - start.places()))
    }

    /// Момент монтажа на шкале с обычной скоростью.
    fn scale_at(&self, at: Time) -> ProjectTime {
        let passed = self.clip.source_time_at(at).ticks() - Performance::ORIGIN.ticks();
        ProjectTime::from_ticks(self.origin.ticks().saturating_add(passed))
    }

    /// Круг, на который приходится момент шкалы с обычной скоростью. Без повтора круг один.
    fn round_at(&self, at: ProjectTime) -> i64 {
        if self.repeats == Repeats::Once {
            return 0;
        }
        match self.pattern.length {
            Anchor::Beat(length) => {
                let passed = self.map.beat_at(at).places() - self.beat.places();
                passed.div_euclid(length.places())
            }
            Anchor::Time(length) => (at.ticks() - self.origin.ticks()).div_euclid(length.ticks()),
        }
    }

    /// Круги, ноты которых слышны в окне клипа. Нота бывает длиннее круга, поэтому берут и те, что начались раньше.
    fn rounds(&self) -> std::ops::RangeInclusive<i64> {
        if self.repeats == Repeats::Once {
            return 0..=0;
        }
        let window = self.clip.source_range();
        let at = |material: Time| {
            let passed = material.ticks() - Performance::ORIGIN.ticks();
            self.round_at(ProjectTime::from_ticks(self.origin.ticks() + passed))
        };
        let (first, last) = (at(window.start()), at(window.end()));
        let start = self.round_start(first);
        let ends = self.pattern.notes().map(|(_, _, note)| note.to);
        let ends = ends.map(|to| self.material_at(start, to));
        let furthest = ends.max().unwrap_or(Performance::ORIGIN);
        let own = self.material_at(start, Anchor::Beat(Beat::ZERO));
        let next = self.material_at(self.round_start(first + 1), Anchor::Beat(Beat::ZERO));
        let length = (next.ticks() - own.ticks()).max(1);
        // Сколько целых кругов назад дотягивается самая долгая нота.
        let reach = (furthest.ticks() - own.ticks()).div_euclid(length).max(0);
        first.saturating_sub(reach + 1)..=last
    }

    /// Ноты клипа по порядку звучания.
    pub fn played(&self) -> Vec<PlayedNote> {
        // Стоп-кадр материал не проходит: играть нечего.
        if self.clip.motion() == ClipMotion::Hold {
            return Vec::new();
        }
        let player = self.clip.performance().map(Performance::instrument);
        let own = self.pattern.parts().filter(|(id, _)| Some(*id) == player);
        let own: Vec<(NoteId, &Note)> = own.flat_map(|(_, part)| part.iter()).collect();
        if own.is_empty() {
            return Vec::new();
        }
        let mut played = Vec::new();
        for round in self.rounds() {
            let start = self.round_start(round);
            let ends = self.repeats == Repeats::Round;
            let end = self.material_at(self.round_start(round + 1), Anchor::Beat(Beat::ZERO));
            for (id, note) in &own {
                let from = self.material_at(start, note.from);
                // Нота за концом круга звучит, только пока паттерн не ходит по кругу.
                if ends && from >= end {
                    continue;
                }
                if played.len() >= MOST_PLAYED {
                    break;
                }
                let to = self.material_at(start, note.to);
                played.extend(self.in_window((*id, round), from, to));
            }
        }
        played.sort_by_key(|note| (note.timeline.start(), note.note, note.round));
        played
    }

    /// Нота, занявшая на материале место от `from` до `to`, в окне клипа. `None` — её там не слышно.
    fn in_window(&self, (note, round): (NoteId, i64), from: Time, to: Time) -> Option<PlayedNote> {
        let [one, other] = [from, to].map(|at| self.clip.timeline_time_of(at));
        let (start, end) = (one.min(other), one.max(other));
        // Опоры разного рода могли разойтись вслед за темпом: нота остаётся хотя бы ударом.
        let end = end.max(Time::from_ticks(start.ticks().saturating_add(1)));
        let window = self.clip.timeline();
        let shown_from = start.max(window.start());
        let shown_to = end.min(window.end());
        let timeline = TimeRange::new(shown_from, shown_to).ok()?;
        Some(PlayedNote {
            note,
            round,
            timeline,
            is_held_over: start < window.start(),
            goes_on: end > window.end(),
        })
    }
}
