//! Запись в документ, части которого держат и другие снимки.
//!
//! Взять клип или дорожку на запись — значит отделить их копию от остальных снимков. Поэтому правки сначала
//! находят, где есть что менять, а после команды [`Project::rejoin`] возвращает общими части, которые копировали
//! зря. Благодаря этому разные указатели означают разное содержимое, и поиск изменённого обходит только их.
use super::{Clip, Marker, Project, Shared, Track, Transition, compound::Montage};
use crate::model::ids::{ClipId, TrackId};
use std::{cell::OnceCell, collections::HashMap};

impl Project {
    /// Дорожки для правки. Список отделяется от соседних снимков, а дорожки и клипы в нём — только те, в
    /// которые запишут.
    pub(super) fn tracks_mut(&mut self) -> &mut Vec<Track> {
        &mut self.montage.tracks
    }

    pub(super) fn markers_mut(&mut self) -> &mut Vec<Marker> {
        &mut self.montage.markers
    }

    pub(super) fn transitions_mut(&mut self) -> &mut Vec<Transition> {
        &mut self.montage.transitions
    }

    pub(super) fn track_mut(&mut self, track: TrackId) -> Option<&mut Track> {
        let row = self.tracks().iter().position(|known| known.id == track)?;
        self.tracks_mut().get_mut(row)
    }

    /// Клип открытого монтажа для правки: отделяется он сам и его дорожка, но не соседние.
    pub(super) fn clip_mut(&mut self, clip: ClipId) -> Option<&mut Clip> {
        self.montage.clip_mut(clip)
    }

    /// Клипы открытого монтажа, у которых есть что менять. Остальные даже не отделяются от соседних снимков.
    pub(super) fn clips_where(
        &mut self,
        has_work: impl Fn(&Clip) -> bool + Copy,
    ) -> impl Iterator<Item = &mut Clip> {
        let has_any = |track: &Track| track.clips.iter().any(has_work);
        let tracks = if self.tracks().iter().any(has_any) {
            self.tracks_mut().as_mut_slice()
        } else {
            // Менять нечего, и сам монтаж тоже остаётся общим.
            &mut []
        };
        tracks
            .iter_mut()
            .filter(move |track| track.clips.iter().any(has_work))
            .flat_map(|track| &mut track.clips)
            .filter(move |clip| has_work(clip))
    }

    /// Возвращает общими с `before` части, которые правка скопировала, но не изменила.
    pub(crate) fn rejoin(&mut self, before: &Self) {
        if self.open_sequence() == before.open_sequence() {
            rejoin_montage(&mut self.montage, &before.montage);
        }
        self.media.rejoin(&before.media);
        self.compounds.rejoin(&before.compounds);
    }
}

impl Project {
    /// Этот же документ, но всё, что в нём такое же, как в `other`, у них общее, и счёт номеров тоже: так лежат две ветки
    /// одного проекта. Сюда приходит документ, прочитанный отдельно.
    #[must_use]
    pub(crate) fn sharing_with(mut self, other: &Self) -> Self {
        self.rejoin(other);
        if self.tables == other.tables {
            self.tables = other.tables.clone();
        }
        if self.objects == other.objects {
            self.objects = other.objects.clone();
        }
        self.band.rejoin(&other.band);
        if self.music == other.music {
            self.music = other.music.clone();
        }
        self.ids = self.ids.joined_with(&other.ids);
        self
    }
}

impl Shared<Montage> {
    /// Клип для правки. Сначала его находят, не отделяя от соседних снимков ни монтажа, ни дорожек.
    pub(super) fn clip_mut(&mut self, clip: ClipId) -> Option<&mut Clip> {
        let mut tracks = self.tracks.iter().enumerate();
        let (row, place) = tracks.find_map(|(row, track)| {
            let place = track.clips.iter().position(|known| known.id == clip)?;
            Some((row, place))
        })?;
        self.tracks.get_mut(row)?.clips.get_mut(place)
    }
}

pub(super) fn rejoin_montage(own: &mut Shared<Montage>, before: &Shared<Montage>) {
    if own.is_same(before) {
        return;
    }
    let is_apart = |(row, track): (usize, &Track)| {
        let there = before.tracks.get(row);
        !there.is_some_and(|there| track.is_same(there))
    };
    if own.tracks.iter().enumerate().any(is_apart) {
        let earlier = Earlier::new(&before.tracks);
        for (row, track) in own.tracks.iter_mut().enumerate() {
            rejoin_track(row, track, &earlier);
        }
    }
    if !own.markers.is_same(&before.markers) {
        own.markers.rejoin(&before.markers);
    }
    if !own.transitions.is_same(&before.transitions) {
        own.transitions.rejoin(&before.transitions);
    }
    own.rejoin(before);
}

fn rejoin_track(row: usize, track: &mut Track, earlier: &Earlier<'_>) {
    let Some(before) = earlier.track(row, track.id) else {
        return;
    };
    if track.is_same(before) {
        return;
    }
    for place in 0..track.clips.len() {
        let clip = &track.clips[place];
        let before = earlier.clip(row, place, clip);
        // Клип отделён, а содержимое прежнее. Список дорожки уже отделён тоже, и запись в него ничего не копирует.
        if let Some(before) = before
            && !clip.is_same(before)
            && clip == before
        {
            track.clips[place] = before.clone();
        }
    }
    track.0.rejoin(&before.0);
}

/// Прежние клипы монтажа по их номерам.
///
/// Правка редко переставляет больше, чем на одно место, поэтому сначала смотрят туда, где клип стоит сейчас,
/// и рядом. Указатель всех номеров строится, только если этого не хватило.
pub(super) struct Earlier<'a> {
    tracks: &'a [Track],
    by_id: OnceCell<HashMap<ClipId, &'a Clip>>,
}

impl<'a> Earlier<'a> {
    pub(super) const fn new(tracks: &'a [Track]) -> Self {
        Self {
            tracks,
            by_id: OnceCell::new(),
        }
    }

    pub(super) fn track(&self, row: usize, track: TrackId) -> Option<&'a Track> {
        let here = self.tracks.get(row).filter(|known| known.id == track);
        here.or_else(|| self.tracks.iter().find(|known| known.id == track))
    }

    /// Каким был клип, который теперь стоит в ряду `row` на месте `place`.
    pub(super) fn clip(&self, row: usize, place: usize, now: &Clip) -> Option<&'a Clip> {
        if let Some(track) = self.tracks.get(row) {
            let near = [Some(place), place.checked_sub(1), place.checked_add(1)];
            let near = near.into_iter().flatten();
            let mut near = near.filter_map(|place| track.clips.get(place));
            // Одинаковый указатель избавляет от чтения самих клипов.
            if let Some(known) = near.find(|known| known.is_same(now) || known.id == now.id) {
                return Some(known);
            }
        }
        let index = self.by_id.get_or_init(|| {
            let clips = self.tracks.iter().flat_map(Track::clips);
            clips.map(|clip| (clip.id, clip)).collect()
        });
        index.get(&now.id).copied()
    }
}
