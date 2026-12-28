//! Начало, от которого отсчитывают две работы, и лишнее в нём.
//!
//! Сам документ лишнего не держит: с последним клипом уходит и ненастроенная дорожка. Но у двоих это выходит не вместе. Из
//! ветки взяли одно удаление — в начале дорожка опустела, а обе стороны держат её ради своих настроек. Уйди она из начала, было
//! бы уже не узнать, кто из двоих что на ней поменял. Поэтому начало помнит лишнюю дорожку, пока она есть у обеих сторон, и ни
//! мигом дольше: нет её хотя бы у одной — ушла она сама, и спорить с этим незачем.
//!
//! Другого лишнего у начала не бывает. Паттерн без клипов документ тоже убирает, но новый его клип всегда отрезан от старого, и
//! берут их вместе.
use super::super::{Project, SequenceId, Sides, Track};
use crate::model::{ids::TrackId, knowledge::Knowledge};

impl Sides<'_> {
    /// Сводит два начала в одно. Его никто не выпускает, и выдать номера тому, что завёл бы пересчёт, некому: понадобись они —
    /// начала не вышло бы, как и при споре.
    pub fn merge_starts(self, knowledge: &Knowledge) -> Option<Project> {
        let merged = self.merge(knowledge).ok();
        let mut merged = merged.filter(|merged| merged.unconfirmed_numbers().is_empty())?;
        merged.leave_numbers();
        Some(merged)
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
