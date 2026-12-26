//! Вода, песок и снег на языке движка: где в видеопамяти их крупинки и как они выглядят.
use crate::{
    engine::{plan::track::PlaybackClip, to_project_time},
    model::{
        physics::{MatterKind, PhysicsKnob as Knob},
        time::Time,
    },
};
use media_engine::timeline::{
    Matter, MatterContent, MatterLook, MatterSource, MatterTexture, Moment,
};
use std::sync::Arc;

#[derive(Debug)]
struct Poured(PlaybackClip);

pub(super) fn content_of(clip: &PlaybackClip) -> MatterContent {
    MatterContent(Arc::new(Poured(clip.clone())))
}

impl MatterSource for Poured {
    fn matter_at(&self, at: Moment<'_>) -> Option<Matter> {
        let clip = self.0.worn_at(at);
        let moment = to_project_time(at.at);
        let look = look_of(&clip, moment)?;
        Some(Matter {
            flow: clip.flow_at(moment)?,
            look,
        })
    }
}

/// `None` — клип не вещество.
fn look_of(clip: &PlaybackClip, moment: Time) -> Option<MatterLook> {
    let physics = clip.physics()?;
    let kind = physics.matter()?;
    let local = clip.local_time(moment);
    let share = |knob| physics.number_at(knob, local) / 100.0;
    let texture = if kind.is_grainy() {
        MatterTexture::Grainy {
            size: share(Knob::GrainSize),
            mottled: share(Knob::Mottled),
        }
    } else {
        // Белеет только вода: ручки пены у остальных нет.
        let foam = match kind {
            MatterKind::Water => share(Knob::Foam),
            _ => 0.0,
        };
        MatterTexture::Smooth { foam }
    };
    Some(MatterLook {
        texture,
        color: physics.tint_at(local),
        shine: if kind.is_grainy() {
            0.0
        } else {
            share(Knob::Shine)
        },
    })
}
