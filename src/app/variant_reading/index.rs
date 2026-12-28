//! Ветка, разложенная по объектам: чей это эффект, где стоит клип, на чём играет мелодия.
use crate::model::{
    creative::{EffectInstance, Transition},
    ids::{ClipId, MarkerId, MediaId, TrackId, TransitionId},
    marker::Marker,
    mask::Mask,
    project::{Clip, Project, SequenceId},
    time::Time,
};
use protocol::ObjectId;
use std::collections::HashMap;

/// Кому принадлежит то, что своей строки на таймлайне не имеет.
#[derive(Debug, Clone, Copy)]
pub(super) enum Home {
    Clip(ClipId),
    Track(TrackId),
    Media(MediaId),
}

/// Клип и где он стоит.
#[derive(Clone, Copy)]
pub(super) struct Seated<'a> {
    pub clip: &'a Clip,
    pub track: TrackId,
    pub sequence: SequenceId,
}

/// Ветка, разложенная так, чтобы о каждой перемене не обходить документ заново.
pub(in crate::app) struct Index<'a> {
    pub(super) document: &'a Project,
    pub(super) clips: HashMap<ClipId, Seated<'a>>,
    pub(super) effects: HashMap<u64, (&'a EffectInstance, Home)>,
    pub(super) masks: HashMap<u64, (&'a Mask, Home)>,
    /// Клип, на котором это играет.
    instruments: HashMap<u64, ClipId>,
    patterns: HashMap<u64, ClipId>,
    notes: HashMap<u64, u64>,
}

impl<'a> Index<'a> {
    pub(in crate::app) fn of(document: &'a Project) -> Self {
        let mut index = Self {
            document,
            clips: HashMap::new(),
            effects: HashMap::new(),
            masks: HashMap::new(),
            instruments: HashMap::new(),
            patterns: HashMap::new(),
            notes: HashMap::new(),
        };
        for (sequence, montage) in document.sequences() {
            for track in montage.tracks() {
                let home = Home::Track(track.id());
                for effect in track.effects().instances() {
                    index.effects.insert(effect.id().value(), (effect, home));
                }
                for clip in track.clips() {
                    index.add_clip(clip, track.id(), sequence);
                }
            }
        }
        for source in document.media_sources() {
            let home = Home::Media(source.id());
            for effect in source.corrections().instances() {
                index.effects.insert(effect.id().value(), (effect, home));
            }
        }
        for (id, pattern) in document.patterns().iter() {
            let notes = pattern.notes();
            let notes = notes.map(|(_, note, _)| (note.value(), id.value()));
            index.notes.extend(notes);
        }
        index
    }

    fn add_clip(&mut self, clip: &'a Clip, track: TrackId, sequence: SequenceId) {
        let home = Home::Clip(clip.id());
        for effect in clip.effects().instances() {
            self.effects.insert(effect.id().value(), (effect, home));
        }
        for (_, mask) in clip.all_masks() {
            self.masks.insert(mask.id().value(), (mask, home));
        }
        if let Some(played) = clip.performance() {
            let instrument = played.instrument().value();
            self.instruments.entry(instrument).or_insert(clip.id());
            for pattern in played.patterns() {
                self.patterns.entry(pattern.value()).or_insert(clip.id());
            }
        }
        let seated = Seated {
            clip,
            track,
            sequence,
        };
        self.clips.insert(clip.id(), seated);
    }

    pub(super) fn home(&self, object: &ObjectId) -> Option<Home> {
        let clip = |clip: Option<&ClipId>| clip.copied().map(Home::Clip);
        match object {
            ObjectId::Clip(id)
            | ObjectId::Pin { clip: id, .. }
            | ObjectId::Zone { clip: id, .. }
            | ObjectId::Force { clip: id, .. } => Some(Home::Clip(ClipId::from_value(*id))),
            ObjectId::Track(id) => Some(Home::Track(TrackId::from_value(*id))),
            ObjectId::Media(id) => Some(Home::Media(MediaId::from_value(*id))),
            ObjectId::Effect(id) => self.effects.get(id).map(|(_, home)| *home),
            ObjectId::Mask(id) => self.masks.get(id).map(|(_, home)| *home),
            ObjectId::Instrument(id) => clip(self.instruments.get(id)),
            ObjectId::Pattern(id) => clip(self.patterns.get(id)),
            ObjectId::Note(id) => clip(self.patterns.get(self.notes.get(id)?)),
            _ => None,
        }
    }

    pub(super) fn marker(&self, id: u64) -> Option<(SequenceId, &'a Marker)> {
        let id = MarkerId::from_value(id);
        let mut montages = self.document.sequences();
        montages.find_map(|(sequence, montage)| {
            let mut markers = montage.markers().iter();
            Some((sequence, markers.find(|marker| marker.id() == id)?))
        })
    }

    /// Переход, монтаж, где он стоит, и миг его склейки.
    pub(super) fn transition(&self, id: u64) -> Option<(SequenceId, &'a Transition, Time)> {
        let id = TransitionId::from_value(id);
        let mut montages = self.document.sequences();
        montages.find_map(|(sequence, montage)| {
            let mut transitions = montage.transitions().iter();
            let own = transitions.find(|own| own.id() == id)?;
            let clip = |id: ClipId| self.clips.get(&id).map(|seated| seated.clip);
            let start = own.joint().incoming().and_then(clip).map(Clip::start);
            let end = || own.joint().outgoing().and_then(clip).map(Clip::end);
            Some((sequence, own, start.or_else(end)?))
        })
    }

    pub(super) fn track_name(&self, id: TrackId) -> Option<&'a str> {
        let mut montages = self.document.sequences();
        montages.find_map(|(_, montage)| {
            let mut tracks = montage.tracks().iter();
            Some(tracks.find(|track| track.id() == id)?.name())
        })
    }
}
