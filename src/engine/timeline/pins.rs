//! Булавки документа на языке движка.
use crate::{
    engine::{plan::track::PlaybackClip, to_project_time},
    model::{
        mask::MaskVector,
        pins::{MOST_PINS, PinKnob},
    },
};
use media_engine::{
    time::MediaTime,
    timeline::{self, Pin, Pinned, PinsSource},
};
use std::sync::Arc;

const _: () = assert!(
    MOST_PINS == timeline::MOST_PINS,
    "документ хранит столько булавок, сколько движок умеет"
);

/// Клип, у которого есть булавки.
#[derive(Debug)]
struct ClipPins(PlaybackClip);

pub(super) fn source_of(clip: &PlaybackClip) -> Arc<dyn PinsSource> {
    Arc::new(ClipPins(clip.clone()))
}

impl PinsSource for ClipPins {
    fn pins_at(&self, at: MediaTime) -> Pinned {
        let local = self.0.local_time(to_project_time(at));
        let point = |MaskVector { x, y }| [x, y].map(f64::from);
        let Some(pins) = self.0.pins() else {
            return Pinned {
                pins: Vec::new(),
                falloff: 1.0,
                mesh: 1,
            };
        };
        let places = pins.places_at(local).into_iter();
        Pinned {
            pins: places
                .map(|pin| Pin {
                    rest: point(pin.rest),
                    place: point(pin.place),
                    turn_degrees: f64::from(pin.turn_degrees),
                    size: f64::from(pin.size),
                })
                .collect(),
            falloff: f64::from(pins.falloff_at(local)),
            mesh: pins.number_at(PinKnob::Mesh, local).round() as u32,
        }
    }
}
