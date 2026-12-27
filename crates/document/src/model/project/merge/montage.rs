//! Слияние одного монтажа: дорожки, клипы, маркеры и переходы.
use super::super::{Clip, Track, compound::Montage, parts};
use crate::model::{
    creative::Transition,
    ids::{ClipId, TrackId},
    inherit::{Inherit, Way, merge_listed, merged_order, pick},
    marker::Marker,
    shared::Shared,
};
use std::collections::HashMap;

/// `[наше, было, их]`.
pub(super) type Three<T> = [T; 3];

/// Сводит один монтаж. Место клипа на дорожке — его время, а не порядковое число.
pub(in crate::model::project) fn merge_montage(sides: Three<Shared<Montage>>) -> Shared<Montage> {
    let [ours, was, theirs] = &sides;
    if ours.is_same(was) {
        return theirs.clone();
    }
    if theirs.is_same(was) {
        return ours.clone();
    }
    let lists = sides.each_ref().map(|side| &**side);
    Shared::new(Montage {
        tracks: merge_tracks(lists.map(|side| side.tracks.as_slice())),
        markers: merge_markers(lists.map(|side| &side.markers)),
        transitions: merge_transitions(lists.map(|side| &side.transitions)),
    })
}

fn merge_markers(sides: Three<&Shared<Vec<Marker>>>) -> Shared<Vec<Marker>> {
    let mut markers = merge_listed(
        sides.map(|side| side.as_slice()),
        Marker::id,
        |own, was, now| own.inherited(was, now, Way::Edits),
    );
    markers.sort_by_key(Marker::at);
    Shared::new(markers)
}

fn merge_transitions(sides: Three<&Shared<Vec<Transition>>>) -> Shared<Vec<Transition>> {
    let lists = sides.map(|side| side.as_slice());
    Shared::new(merge_listed(lists, Transition::id, pick))
}

fn merge_tracks(sides: Three<&[Track]>) -> Vec<Track> {
    let clips = merge_clips(sides);
    let mut tracks = merge_listed(sides, Track::id, |own, was, now| {
        merge_track([own, was, now]).into()
    });
    for track in &mut tracks {
        let lists = sides.map(|side| {
            let track = side.iter().find(|known| known.id() == track.id());
            let clips = track.map_or(&[][..], Track::clips);
            clips.iter().map(Clip::id).collect::<Vec<ClipId>>()
        });
        let order = merged_order([&lists[0], &lists[1], &lists[2]]);
        let placed = order.iter().filter_map(|id| clips.get(id));
        let placed = placed.filter(|(at, _)| *at == track.id());
        let mut placed: Vec<Clip> = placed.map(|(_, clip)| clip.clone()).collect();
        placed.sort_by_key(Clip::start);
        track.clips = placed;
    }
    tracks
}

/// Сама дорожка. Клипы в неё кладут потом: один из двоих мог унести клип на другую.
fn merge_track([own, was, now]: Three<&Track>) -> parts::Track {
    // Перечислены все поля: забытое новое поле не соберётся.
    parts::Track {
        id: now.id,
        kind: pick(&own.kind, &was.kind, &now.kind),
        name: pick(&own.name, &was.name, &now.name),
        clips: Vec::new(),
        clip_intervals: Default::default(),
        visible: pick(&own.visible, &was.visible, &now.visible),
        locked: pick(&own.locked, &was.locked, &now.locked),
        muted: pick(&own.muted, &was.muted, &now.muted),
        mix: own.mix.inherited(&was.mix, &now.mix, Way::Edits),
        effects: own
            .effects
            .inherited(&was.effects, &now.effects, Way::Edits),
    }
}

/// Клипы, которые остались, и дорожка каждого.
fn merge_clips(sides: Three<&[Track]>) -> HashMap<ClipId, (TrackId, Clip)> {
    let known = sides.map(|tracks| -> HashMap<ClipId, (TrackId, &Clip)> {
        let clips = tracks.iter().flat_map(|track| {
            let clips = track.clips().iter();
            clips.map(|clip| (clip.id(), (track.id(), clip)))
        });
        clips.collect()
    });
    let [ours, was, theirs] = &known;
    let ids = ours
        .keys()
        .chain(theirs.keys().filter(|id| !ours.contains_key(id)));
    let merged = ids.filter_map(|id| {
        let clip = match (ours.get(id), was.get(id), theirs.get(id)) {
            (Some(own), Some(was), Some(now)) => {
                let track = pick(&own.0, &was.0, &now.0);
                (track, merge_clip([own.1, was.1, now.1]))
            }
            (Some(own), None, _) => (own.0, own.1.clone()),
            (None, None, Some(now)) => (now.0, now.1.clone()),
            // Один из двоих его убрал.
            _ => return None,
        };
        Some((*id, clip))
    });
    merged.collect()
}

/// Клип, которого коснулись порознь. Чего не менял один, берётся у другого тем же указателем.
fn merge_clip([own, was, now]: Three<&Clip>) -> Clip {
    if own.is_same(was) {
        now.clone()
    } else if now.is_same(was) || own.is_same(now) {
        own.clone()
    } else {
        own.inherited(was, now, Way::Edits).with_own_labels(None)
    }
}
