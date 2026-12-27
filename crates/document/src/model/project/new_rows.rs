//! Дорожки, которые программа заводит сама, когда клипу не нашлось места.
//!
//! Двое от одной версии кладут по титру, и дорожки для титров ещё нет: каждому её завели бы свою. Второму она уже ни к чему,
//! его титр ложится рядом с первым. Дорожку никто из них не называл, поэтому это та же самая правка.
use super::{Clip, Project, SequenceId, Track};
use crate::model::ids::{ClipId, TrackId};
use std::collections::{BTreeMap, BTreeSet};

impl Project {
    /// Этот же снимок с дорожками, которые тем временем появились в `later`, но пустыми. `None` — новых там нет.
    pub(crate) fn with_new_rows_of(&self, sequence: SequenceId, later: &Self) -> Option<Self> {
        let known: BTreeSet<TrackId> = self.track_ids(sequence);
        let montage = later.montage(sequence)?;
        let is_new = |track: &&Track| !known.contains(&track.id());
        let mut above = Vec::new();
        let mut rows: BTreeMap<Option<TrackId>, Vec<Track>> = BTreeMap::new();
        // Новая дорожка встаёт туда же, где она стоит у другого: над той же прежней.
        for track in montage.tracks() {
            if is_new(&track) {
                let mut empty = track.clone();
                empty.clips = Vec::new();
                empty.invalidate_clip_intervals();
                above.push(empty);
            } else if !above.is_empty() {
                rows.insert(Some(track.id()), std::mem::take(&mut above));
            }
        }
        rows.entry(None).or_default().extend(above);
        if rows.values().all(Vec::is_empty) {
            return None;
        }
        let mut wider = self.clone();
        let done = wider.in_sequence(sequence, |project| {
            let tracks = std::mem::take(project.tracks_mut());
            let tracks = tracks.into_iter().flat_map(|track| {
                let above = rows.remove(&Some(track.id())).unwrap_or_default();
                above.into_iter().chain([track])
            });
            let mut tracks: Vec<Track> = tracks.collect();
            tracks.extend(rows.into_values().flatten());
            *project.tracks_mut() = tracks;
        });
        done.ok().map(|()| wider)
    }

    /// Две пробы одной правки отличаются только тем, на какую из дорожек, которых в `before` не было, легли клипы.
    pub(crate) fn is_laid_like(&self, other: &Self, before: &Self, sequence: SequenceId) -> bool {
        let known = before.track_ids(sequence);
        let clips_before: BTreeSet<ClipId> = match before.montage(sequence) {
            Some(montage) => montage.clips().map(Clip::id).collect(),
            None => return false,
        };
        let [own, others] = [self, other].map(|document| {
            let montage = document.montage(sequence).into_iter();
            let tracks = montage.flat_map(|montage| montage.tracks());
            let placed = tracks.flat_map(|track| {
                let clips = track.clips().iter();
                clips.map(move |clip| (clip.id(), (track.id(), clip)))
            });
            placed.collect::<BTreeMap<_, _>>()
        });
        // Номера созданного разошлись вместе с дорожкой, а порядок создания у обеих проб один.
        own.len() == others.len()
            && own
                .iter()
                .zip(&others)
                .all(|((id, own), (other_id, other))| {
                    let is_one = id == other_id || !clips_before.contains(id);
                    let is_new_row = !known.contains(&own.0) && !known.contains(&other.0);
                    is_one
                        && own.1.timeline() == other.1.timeline()
                        && own.1.stream() == other.1.stream()
                        && (own.0 == other.0 || is_new_row)
                })
    }

    fn track_ids(&self, sequence: SequenceId) -> BTreeSet<TrackId> {
        let montage = self.montage(sequence).into_iter();
        let tracks = montage.flat_map(|montage| montage.tracks());
        tracks.map(Track::id).collect()
    }
}
