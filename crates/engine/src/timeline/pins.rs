//! Булавки документа на языке движка.
use crate::{
    model::{
        mask::MaskVector,
        pins::{MOST_PINS, PinKnob},
    },
    plan::track::PlaybackClip,
    timeline::to_project_time,
};
use media_engine::timeline::{self, Pin, Pinned, PinsSource};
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
    fn pins_at(&self, at: media_engine::timeline::Moment<'_>) -> Pinned {
        let clip = self.0.worn_at(at);
        let local = clip.local_time(to_project_time(at.at));
        let point = |MaskVector { x, y }| [x, y].map(f64::from);
        let Some(pins) = clip.pins() else {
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
