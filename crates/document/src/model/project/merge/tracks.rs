//! Дорожки после слияния: какие ушли вместе с последним клипом, какие остались ради своих настроек и как их теперь зовут.
//!
//! Правило одно с правкой и открытием файла ([`Track::is_spare`]): пустую и ничем не настроенную дорожку документ не держит, а
//! настроенную не убирает никто, кроме руки.
use super::super::{Project, SequenceId, Sides, Track, TrackKind};
use crate::model::ids::TrackId;

/// Дорожки, которым даёт имена программа.
const KINDS: [TrackKind; 3] = [TrackKind::Video, TrackKind::Text, TrackKind::Audio];

impl Sides<'_> {
    /// Начало и обе стороны, в которых пустые дорожки, ушедшие сами, снова на месте. Убирать их никто не просил: это следствие,
    /// и спорить с ним незачем.
    ///
    /// Возвращают дорожку той стороне, у которой она ушла вместе с последним клипом, если другая её тем временем настроила. А в
    /// начале лишнего ровно столько, сколько его есть у обеих ([`Sides::even_base`]).
    ///
    /// `None` — таких дорожек нет, и это почти всегда.
    pub(super) fn with_even_tracks(self) -> Option<[Project; 3]> {
        let returned = |side: &Project, tracks: Vec<(SequenceId, Track)>, rows: &Project| {
            let mut side = side.clone();
            for (sequence, track) in tracks {
                side.return_track(sequence, track, rows);
            }
            side
        };
        let base = self.even_base();
        let sides = Sides {
            base: base.as_ref().unwrap_or(self.base),
            ..self
        };
        let ours = sides.tracks_to_return(self.ours, self.theirs);
        let theirs = sides.tracks_to_return(self.theirs, self.ours);
        if base.is_none() && ours.is_empty() && theirs.is_empty() {
            return None;
        }
        let ours = returned(self.ours, ours, sides.base);
        let theirs = returned(self.theirs, theirs, sides.base);
        let base = base.unwrap_or_else(|| self.base.clone());
        Some([base, ours, theirs])
    }

    /// Дорожки, которые `side` опустошила и отпустила, а `other` настроила.
    fn tracks_to_return(self, side: &Project, other: &Project) -> Vec<(SequenceId, Track)> {
        let montages = self.base.sequences().filter(|(sequence, montage)| {
            let own = side.montage(*sequence);
            own.is_some_and(|own| !own.is_same(montage))
        });
        let tracks = montages.flat_map(|(sequence, montage)| {
            let tracks = montage.tracks().iter();
            let gone = tracks.filter(move |was| {
                let went_empty = !was.is_set_up() && !was.clips().is_empty();
                went_empty
                    && !side.has_track(sequence, was.id())
                    && track_in(other, sequence, was.id()).is_some_and(Track::is_set_up)
            });
            gone.map(move |was| (sequence, was.clone()))
        });
        tracks.collect()
    }
}

fn track_in(project: &Project, sequence: SequenceId, track: TrackId) -> Option<&Track> {
    let montage = project.montage(sequence)?;
    montage.tracks().iter().find(|known| known.id() == track)
}

impl Project {
    pub(super) fn has_track(&self, sequence: SequenceId, track: TrackId) -> bool {
        track_in(self, sequence, track).is_some()
    }

    /// Убирает дорожку `track`, которая здесь лишняя.
    pub(super) fn drop_track(&mut self, sequence: SequenceId, track: TrackId) {
        let dropped = self.in_sequence(sequence, |project| {
            project.remove_tracks(|own| own.id() == track)
        });
        debug_assert!(dropped.is_ok(), "монтаж только что нашли");
    }

    /// Возвращает на место опустевшую дорожку `track`: под того же соседа, что и в `rows`.
    pub(super) fn return_track(&mut self, sequence: SequenceId, mut track: Track, rows: &Project) {
        let rows = rows.montage(sequence);
        let rows = rows.map(|montage| montage.tracks()).unwrap_or_default();
        let above = rows.iter().take_while(|known| known.id() != track.id());
        let above: Vec<TrackId> = above.map(Track::id).collect();
        track.clips.clear();
        let returned = self.in_sequence(sequence, |project| {
            let mut known = project.tracks().iter();
            let place = known.rposition(|known| above.contains(&known.id()));
            let place = place.map_or(0, |place| place + 1);
            project.tracks_mut().insert(place, track);
            for kind in KINDS {
                project.close_number_gaps(kind);
            }
        });
        debug_assert!(returned.is_ok(), "монтаж только что нашли");
    }

    /// Дорожки, с которых взяли последний клип: рукой одного они ушли бы вместе с ним. Настроенная остаётся: иначе чужой
    /// эффект или громкость пропали бы молча.
    pub(super) fn drop_emptied_tracks(&mut self, sides: Sides<'_>) {
        let is_empty = self.sequences().any(|(_, montage)| {
            let mut tracks = montage.tracks().iter();
            tracks.any(|track| track.is_spare())
        });
        if !is_empty {
            return;
        }
        // Пустую с самого начала оставили нарочно: сюда ещё положат клип.
        let sides = [sides.base, sides.ours, sides.theirs];
        let was_needed = |track: &Track| sides.iter().any(|side| side.needs_track(track.id()));
        let sequences: Vec<SequenceId> = self.sequences().map(|(sequence, _)| sequence).collect();
        for sequence in sequences {
            let swept = self.in_sequence(sequence, |project| project.remove_tracks(was_needed));
            debug_assert!(swept.is_ok(), "монтаж только что перечислен");
        }
    }

    /// Имена, которые программа дала дорожкам: двое, добавив по дорожке, назвали обе «V2». Монтаж, где дорожки менял один,
    /// остаётся с его именами.
    pub(super) fn renumber_tracks(&mut self, sides: Sides<'_>) {
        let list = |project: &Project, sequence| -> Vec<_> {
            let montage = project.montage(sequence);
            let tracks = montage.map(|montage| montage.tracks()).unwrap_or_default();
            tracks
                .iter()
                .map(|track| (track.id(), track.kind()))
                .collect()
        };
        let sequences: Vec<SequenceId> = self.sequences().map(|(sequence, _)| sequence).collect();
        for sequence in sequences {
            let [ours, was, theirs] =
                [sides.ours, sides.base, sides.theirs].map(|project| list(project, sequence));
            if ours == was || theirs == was {
                continue;
            }
            let renamed = self.in_sequence(sequence, |project| {
                for kind in KINDS {
                    project.close_number_gaps(kind);
                }
            });
            debug_assert!(renamed.is_ok(), "монтаж только что перечислен");
        }
    }
}
