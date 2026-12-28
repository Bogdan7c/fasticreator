//! Начало, от которого отсчитывают две работы, и лишнее в нём.
//!
//! Сам документ лишнего не держит: с последним клипом уходит и ненастроенная дорожка. Но у двоих это выходит не вместе. Из
//! ветки взяли одно удаление — в начале дорожка опустела, а обе стороны держат её ради своих настроек. Уйди она из начала, было
//! бы уже не узнать, кто из двоих что на ней поменял. Поэтому начало помнит лишнюю дорожку, пока она есть у обеих сторон, и ни
//! мигом дольше: нет её хотя бы у одной — ушла она сама, и спорить с этим незачем.
//!
//! Другого лишнего у начала не бывает. Паттерн без клипов документ тоже убирает, но новый его клип всегда отрезан от старого, и
//! берут их вместе.
use super::{
    super::{Choice, Pick, Project, SequenceId, Sides, Track},
    Dispute, Reason,
};
use crate::model::{ids::TrackId, knowledge::Knowledge};
use std::collections::BTreeSet;

/// Как одна из правок сдвинула начало.
#[derive(Debug, Clone)]
pub struct Step {
    pub from: Project,
    pub to: Project,
}

impl Sides<'_> {
    /// Сводит два начала в одно: к `ours` добавляется всё, что поменяли в `theirs`. О чём они спорят, остаётся как в `ours`, и только
    /// оно: верни мы из-за одного свойства весь документ — вместе с ним пропало бы и то, о чём никто не спорил.
    ///
    /// `later` — шаги, которыми начало пришло к `ours`. Поменяли в них то же самое, значит, это уже их дело, даже если значение в итоге
    /// вышло прежним: по одним снимкам этого не видно.
    pub fn merge_starts(self, later: &[Step], knowledge: &Knowledge) -> Project {
        let mut disputed = self.changed_again(later);
        // С каждым кругом спорного больше, поэтому кругов не больше, чем перемен.
        loop {
            let known = disputed.len();
            let chosen = if disputed.is_empty() {
                None
            } else {
                let yielding = self.base.changes_at(self.theirs, &disputed);
                let choice = Choice::Except(yielding);
                match self.base.choose(self.theirs, &choice, knowledge) {
                    Ok(chosen) => Some(chosen.document),
                    // Кроме спорного, там ничего и не меняли.
                    Err(_) => return self.ours.clone(),
                }
            };
            let sides = Sides {
                theirs: chosen.as_ref().unwrap_or(self.theirs),
                ..self
            };
            match sides.merge(knowledge) {
                Ok(mut merged) if merged.unconfirmed_numbers().is_empty() => {
                    merged.leave_numbers();
                    return merged;
                }
                // Пересчёт завёл новое, а выдать ему номер некому: начало никто не выпускает. Сегодня он при слиянии ничего не заводит.
                Ok(_) => return self.ours.clone(),
                Err(disputes) => disputed.extend(disputes.iter().map(Dispute::of_theirs)),
            }
            if disputed.len() == known {
                return self.ours.clone();
            }
        }
    }

    /// Что из перемен другой стороны поменяли и эти шаги.
    fn changed_again(self, later: &[Step]) -> BTreeSet<Pick> {
        if later.is_empty() {
            return BTreeSet::new();
        }
        let theirs = self.theirs.claims_since(self.base);
        let again = later.iter().flat_map(|step| {
            let changed = step.to.claims_since(&step.from);
            let disputed = theirs.disputed_by(&changed).into_iter();
            disputed
                .map(|(own, _)| Pick::Part(own.unit))
                .collect::<Vec<_>>()
        });
        again.collect()
    }

    /// Начало, в котором лишних дорожек ровно столько, сколько их есть у обеих сторон. `None` — такое оно и есть, и это почти всегда.
    pub(crate) fn even_base(self) -> Option<Project> {
        let lost = self.tracks_lost_by_base();
        let spare = self.spare_tracks_of_base();
        if lost.is_empty() && spare.is_empty() {
            return None;
        }
        let mut base = self.base.clone();
        for (sequence, track) in spare {
            base.drop_track(sequence, track);
        }
        for (sequence, track) in lost {
            base.return_track(sequence, track, self.theirs);
        }
        Some(base)
    }

    /// Дорожки обеих сторон, которых нет в начале, — пустыми и ненастроенными. Дважды один номер не выдают, значит, потеряло их
    /// начало, а какими они были, уже не узнать.
    fn tracks_lost_by_base(self) -> Vec<(SequenceId, Track)> {
        let montages = self.theirs.sequences().filter(|(sequence, montage)| {
            let (was, own) = (self.base.montage(*sequence), self.ours.montage(*sequence));
            was.zip(own)
                .is_some_and(|(was, own)| !own.is_same(&was) && !montage.is_same(&was))
        });
        let tracks = montages.flat_map(|(sequence, montage)| {
            let shared = montage.tracks().iter().filter(move |track| {
                !self.base.has_track(sequence, track.id())
                    && self.ours.has_track(sequence, track.id())
            });
            shared.map(move |track| {
                let empty = Track::new(track.id(), track.kind(), track.name());
                (sequence, empty)
            })
        });
        tracks.collect()
    }

    /// Лишние дорожки начала, которых нет хотя бы у одной стороны.
    fn spare_tracks_of_base(self) -> Vec<(SequenceId, TrackId)> {
        let montages = self.base.sequences();
        let tracks = montages.flat_map(|(sequence, montage)| {
            let spare = montage.tracks().iter().filter(move |track| {
                let is_shared = [self.ours, self.theirs]
                    .iter()
                    .all(|side| side.has_track(sequence, track.id()));
                track.is_spare() && !is_shared && !self.base.needs_track(track.id())
            });
            spare.map(move |track| (sequence, track.id()))
        });
        tracks.collect()
    }
}

impl Dispute {
    /// Что в споре поменяла другая сторона. Нарушенное правило называет вещь целиком: спорное в ней по частям не узнать.
    const fn of_theirs(&self) -> Pick {
        match self.reason {
            Reason::SamePart => Pick::Part(self.theirs),
            Reason::SameSpot | Reason::Broken(_) => Pick::Object(self.theirs.object),
        }
    }
}

impl Project {
    /// Возвращает дорожки, которые ушли отсюда сами, если они есть у обеих сторон: какими они были в `was`, такими
    /// начало их и запомнит.
    pub(crate) fn recall_tracks(&mut self, was: &Self, sides: [&Self; 2]) {
        let mut gone = Vec::new();
        for (sequence, montage) in was.sequences() {
            if self.montage(sequence).is_none() {
                continue;
            }
            let tracks = montage.tracks().iter().filter(|track| {
                let mut sides = sides.iter();
                let is_shared = sides.all(|side| side.has_track(sequence, track.id()));
                is_shared && !self.has_track(sequence, track.id())
            });
            gone.extend(tracks.map(|track| (sequence, track.clone())));
        }
        for (sequence, track) in gone {
            self.return_track(sequence, track, was);
        }
    }
}
