//! Документ с выбранной частью чужих перемен: чего не выбрали, остаётся прежним.
//!
//! Здесь только переносят значения. Что без чего не живёт, решено раньше ([`super::parts`]), а верен ли итог, сверят после.
use super::super::{
    Clip, ClipContent, Compound, Project, SequenceId, Track, TrackKind, compound::Montage, parts,
    place::Place,
};
use crate::model::{
    creative::Transition,
    difference::{Compare, DocumentObject, Property},
    dispute::COPIES,
    frame_place::FramePlaces,
    ids::{ClipId, TrackId},
    marker::Marker,
    media::MediaKind,
    shared::Shared,
    text::LETTERS,
    wanted::{Basket, Picked, TakesOrder, Wanted, take_listed},
};
use std::{collections::HashMap, sync::Arc};

/// Клип ушёл в другой монтаж под прежним номером.
pub(super) const MONTAGE: Property = Property::Field("montage");
/// Содержимое клипа стало другим целиком.
pub(super) const CONTENT: Property = Property::Field("content");

impl Project {
    /// Этот документ, в который перенесли выбранное из `now`. Показанное и выведенное ещё не пересчитано.
    pub(super) fn with_taken(&self, now: &Self, basket: &Basket) -> Self {
        let picked = basket.at(Place::MAIN);
        let mut taken = self.clone();
        taken.take_settings(now, picked);
        taken.media.take(&now.media, picked);
        taken.formats.take(&now.formats, picked);
        taken.objects.take(&now.objects, picked);
        taken.tables.take(&now.tables, picked);
        taken.band.take(&now.band, picked);
        taken.montage = take_montage([&self.montage, &now.montage], Place::MAIN, basket);
        taken.compounds.take(&now.compounds, basket);
        taken.know_streams_of([self, now]);
        taken.name_tracks_after([self, now]);
        for one in [self, now] {
            taken.rejoin(one);
        }
        taken
    }

    /// Звук, который внутри графики появился: копии, получившей свою звуковую половину, пересчёт завёл бы ещё одну. Поэтому о
    /// нём помнят, только когда пришли половины всех копий; иначе их заведёт пересчёт. Половина, оставшаяся в графике, которую не
    /// взяли, тоже не пришла: сочти её пришедшей — и слияние решило бы, что звук был всегда, а потом завело бы второй. А если
    /// половин нет и в самой работе, их отделили рукой: хватит того, что пришёл сам звук.
    fn know_streams_of(&mut self, [own, now]: [&Self; 2]) {
        for graphic in now.compounds() {
            let id = graphic.id();
            let Some(was) = own.compound(id).map(Compound::streams) else {
                continue;
            };
            if was == graphic.streams() {
                continue;
            }
            let halves = now.sequences().flat_map(|(sequence, montage)| {
                let shown = montage
                    .clips()
                    .filter(move |clip| clip.compound() == Some(id) && !was.has(clip.stream()));
                shown.map(move |clip| (sequence, clip.id()))
            });
            let halves: Vec<_> = halves.collect();
            let mut known = halves.iter();
            let has_all = known.all(|(sequence, clip)| self.clip_in(*sequence, *clip).is_some());
            let inside = self.montage(SequenceId::Compound(id));
            let has_come = inside.is_some_and(|montage| {
                let (here, there) = (montage.streams(), graphic.streams());
                let mut kinds = [MediaKind::Video, MediaKind::Audio].into_iter();
                kinds.all(|kind| here.has(kind) || was.has(kind) || !there.has(kind))
            });
            if has_all
                && (has_come || !halves.is_empty())
                && let Some(own) = self.compounds.find_mut(id)
            {
                own.set_streams(graphic.streams());
            }
        }
    }

    /// Имена, которые дорожкам дала программа, — это их порядковые номера. Дорожек вышло столько же, сколько у другой
    /// стороны, — имена её, а если набор новый, их считают заново.
    fn name_tracks_after(&mut self, [own, now]: [&Self; 2]) {
        let list = |project: &Self, sequence| -> Vec<(TrackId, String, bool)> {
            let montage = project.montage(sequence).into_iter();
            let tracks = montage.flat_map(|montage| montage.tracks());
            let named = tracks.map(|track| {
                let is_automatic = track.has_automatic_name();
                (track.id(), track.name().to_owned(), is_automatic)
            });
            named.collect()
        };
        let same = |one: &[(TrackId, String, bool)], other: &[(TrackId, String, bool)]| {
            one.iter()
                .map(|one| one.0)
                .eq(other.iter().map(|one| one.0))
        };
        let sequences: Vec<_> = self.sequences().map(|(sequence, _)| sequence).collect();
        for sequence in sequences {
            let tracks = list(self, sequence);
            if same(&tracks, &list(own, sequence)) {
                continue;
            }
            let there = list(now, sequence);
            let is_like_there = same(&tracks, &there);
            let named = self.in_sequence(sequence, |project| {
                if !is_like_there {
                    for kind in [TrackKind::Video, TrackKind::Text, TrackKind::Audio] {
                        project.close_number_gaps(kind);
                    }
                    return;
                }
                for (track, (_, name, is_automatic)) in project.tracks_mut().iter_mut().zip(there) {
                    if is_automatic && track.has_automatic_name() && track.name != name {
                        track.name = name;
                    }
                }
            });
            debug_assert!(named.is_ok(), "монтаж только что перечислен");
        }
    }

    /// То, что ни одному объекту не принадлежит.
    fn take_settings(&mut self, now: &Self, picked: Picked<'_>) {
        let has = |property| picked.takes(DocumentObject::Project, property);
        let wanted = Wanted::of(&has);
        for edit in now.settings.edits_since(self.settings) {
            if wanted.has(edit.property()) {
                let changed = self.settings.with_edit(edit);
                debug_assert!(changed.is_ok(), "значение взято у верного документа");
                self.settings = changed.unwrap_or(self.settings);
            }
        }
        wanted.put("speech_fixes", &mut self.speech_fixes, &now.speech_fixes);
        if !Arc::ptr_eq(&self.music, &now.music) {
            Arc::make_mut(&mut self.music).take(&now.music, wanted);
        }
    }
}

/// Один монтаж: `[свой, чужой]`.
pub(in crate::model::project) fn take_montage(
    [own, now]: [&Shared<Montage>; 2],
    place: Place,
    basket: &Basket,
) -> Shared<Montage> {
    if own.is_same(now) {
        return own.clone();
    }
    let picked = basket.at(place);
    let markers = take_markers([&own.markers, &now.markers], picked);
    // Вместе со свёрнутыми клипами переход уезжает в другой монтаж под прежним номером: в новом он появляется, в старом его нет.
    let has_come_or_left = |transition| {
        let object = DocumentObject::Transition(transition);
        let is_listed = picked.creates(object) || picked.removes(object);
        is_listed || basket.takes_anywhere(object, MONTAGE)
    };
    let transitions = take_listed(
        [&own.transitions, &now.transitions],
        Transition::id,
        has_come_or_left,
        TakesOrder::No,
        |own, now| {
            let is_taken = picked.touches(DocumentObject::Transition(own.id()));
            if is_taken { now } else { own }.clone()
        },
    );
    Shared::new(Montage {
        tracks: take_tracks([&own.tracks, &now.tracks], place, basket),
        markers: Shared::new(markers),
        transitions: Shared::new(transitions),
    })
}

fn take_markers([own, now]: [&[Marker]; 2], picked: Picked<'_>) -> Vec<Marker> {
    let take = |own: &Marker, now: &Marker| {
        let has = |property| picked.takes(DocumentObject::Marker(own.id()), property);
        let mut taken = own.clone();
        taken.take(now, Wanted::of(&has));
        taken
    };
    let mut markers = picked.listed(
        [own, now],
        Marker::id,
        DocumentObject::Marker,
        TakesOrder::No,
        take,
    );
    markers.sort_by_key(Marker::at);
    markers
}

fn take_tracks([own, now]: [&[Track]; 2], place: Place, basket: &Basket) -> Vec<Track> {
    let picked = basket.at(place);
    let mut clips = take_clips([own, now], place, basket);
    let mut tracks = picked.listed(
        [own, now],
        Track::id,
        DocumentObject::Track,
        TakesOrder::No,
        |own, now| take_track([own, now], picked).into(),
    );
    for track in &mut tracks {
        let mut placed = clips.remove(&track.id()).unwrap_or_default();
        placed.sort_by_key(Clip::start);
        for beside in placed.chunk_by_mut(|one, next| one.start() == next.start()) {
            order_like_there(beside, track.id(), [own, now]);
        }
        track.clips = placed;
    }
    // Дорожка уходит вместе с клипами, которые на ней стояли: порознь их не берут.
    debug_assert!(clips.is_empty(), "клипам не досталось дорожки");
    tracks
}

/// Клипы, которые начинаются в один миг: сдвинутые работой встают в том же порядке, что и в ней. От него зависит, кто поверх
/// кого и между кем стоит переход.
fn order_like_there(beside: &mut [Clip], track: TrackId, [own, now]: [&[Track]; 2]) {
    if beside.len() < 2 {
        return;
    }
    let place_in = |tracks: &[Track], clip: &Clip| {
        let clips = tracks.iter().find(|known| known.id() == track)?.clips();
        let at = |known: &Clip| known.id() == clip.id() && known.start() == clip.start();
        clips.iter().position(at)
    };
    let has_come = beside.iter().any(|clip| place_in(own, clip).is_none());
    let are_there = beside.iter().all(|clip| place_in(now, clip).is_some());
    if has_come && are_there {
        beside.sort_by_key(|clip| place_in(now, clip));
    }
}

/// Сама дорожка. Клипы в неё кладут потом: выбрать могли и переезд клипа.
fn take_track([own, now]: [&Track; 2], picked: Picked<'_>) -> parts::Track {
    let object = DocumentObject::Track(own.id());
    let has = |property| picked.takes(object, property);
    let wanted = Wanted::of(&has);
    let mut taken = parts::Track::clone(own);
    taken.take(now, wanted);
    taken.mix.take(&now.mix, wanted);
    let order = picked.order_of(object, "effects");
    taken.effects.take(&now.effects, order, picked);
    taken.clips = Vec::new();
    taken.clip_intervals = Default::default();
    taken
}

/// Клипы по дорожкам, на которых они теперь стоят.
fn take_clips(
    [own, now]: [&[Track]; 2],
    place: Place,
    basket: &Basket,
) -> HashMap<TrackId, Vec<Clip>> {
    let picked = basket.at(place);
    let [own, now] = [own, now].map(|tracks| -> Vec<(ClipId, TrackId, &Clip)> {
        let clips = tracks.iter().flat_map(|track| {
            let clips = track.clips().iter();
            clips.map(|clip| (clip.id(), track.id(), clip))
        });
        clips.collect()
    });
    let [known, there] = [&own, &now].map(|clips| -> HashMap<ClipId, (TrackId, &Clip)> {
        let clips = clips.iter();
        clips
            .map(|(id, track, clip)| (*id, (*track, *clip)))
            .collect()
    });
    let mut placed: HashMap<TrackId, Vec<Clip>> = HashMap::new();
    let mut put = |track, clip| placed.entry(track).or_default().push(clip);
    for (id, track, clip) in own {
        let object = DocumentObject::Clip(id);
        match there.get(&id) {
            Some((moved_to, now)) => {
                let is_moved = picked.takes(object, Property::Field("track"));
                let track = if is_moved { *moved_to } else { track };
                put(track, clip.with_taken(now, place, basket));
            }
            None if picked.removes(object) || basket.takes_anywhere(object, MONTAGE) => {}
            None => put(track, clip.clone()),
        }
    }
    for (id, track, clip) in now {
        let object = DocumentObject::Clip(id);
        let is_wanted = picked.creates(object) || picked.takes(object, MONTAGE);
        if !known.contains_key(&id) && is_wanted {
            put(track, clip.clone());
        }
    }
    placed
}

impl Clip {
    /// Этот клип с выбранным у `now`.
    pub(in crate::model::project) fn with_taken(
        &self,
        now: &Self,
        place: Place,
        basket: &Basket,
    ) -> Self {
        if self.is_same(now) {
            return self.clone();
        }
        let id = self.id;
        let object = DocumentObject::Clip(id);
        let picked = basket.at(place);
        let has = |property| picked.takes(object, property);
        let wanted = Wanted::of(&has);
        let mut taken = parts::Clip::clone(self);
        Compare::take(&mut taken, now, wanted);
        taken.take_content(now, picked, wanted);
        taken.style.take(&now.style, wanted);
        taken.keyframes.take_wanted(&now.keyframes, wanted);
        let effects = picked.order_of(object, "effects");
        taken.effects.take(&now.effects, effects, picked);
        let masks = picked.order_of(object, "masks");
        taken.masks.take(&now.masks, masks, picked);
        let silhouette = picked.order_of(object, "silhouette");
        taken.silhouette.take(&now.silhouette, silhouette, picked);
        taken.pins.take(&now.pins, id, picked);
        if wanted.has_field(COPIES) {
            taken.copies.clone_from(&now.copies);
        } else if let Some((own, now)) = taken.copies.as_mut().zip(now.copies.as_ref()) {
            own.take_all(now, id, picked);
        }
        FramePlaces::take(&mut taken.frames, &now.frames, |format| {
            let format = Place {
                format: Some(format),
                ..place
            };
            basket.at(format).touches(object)
        });
        let taken: Self = taken.into();
        if taken == *self { self.clone() } else { taken }
    }
}

impl parts::Clip {
    fn take_content(&mut self, now: &Self, picked: Picked<'_>, wanted: Wanted<'_>) {
        if wanted.has(CONTENT) {
            // Титр приходит и уходит вместе с содержимым.
            self.content.clone_from(&now.content);
            self.text_presentation.clone_from(&now.text_presentation);
            return;
        }
        match (&mut self.content, &now.content) {
            (ClipContent::Simulation(own), ClipContent::Simulation(now)) => {
                own.take_all(now, self.id, picked);
            }
            (ClipContent::Shape(own), ClipContent::Shape(now)) => {
                own.take_all(now, self.id, picked);
            }
            (ClipContent::Instrument(own), ClipContent::Instrument(now)) => {
                own.take_all(now, self.id, picked);
            }
            (ClipContent::Text { text: own }, ClipContent::Text { text: now }) => {
                wanted.put(LETTERS, own, now);
            }
            _ => {}
        }
        let presentations = self.text_presentation.as_mut();
        if let Some((own, now)) = presentations.zip(now.text_presentation.as_ref()) {
            own.take_parts(now, wanted);
        }
    }
}
