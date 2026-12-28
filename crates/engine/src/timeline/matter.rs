//! Вещество на языке движка: где в видеопамяти крупинки воды и песка, где дым и огонь, и как всё это выглядит.
use crate::{
    model::{
        physics::{MatterKind, Physics, PhysicsKnob as Knob},
        time::Time,
    },
    plan::track::PlaybackClip,
    timeline::to_project_time,
};
use media_engine::timeline::{
    GasLook, Matter, MatterContent, MatterLook, MatterSource, MatterTexture, Moment,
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
        let physics = clip.physics()?;
        let (kind, local) = (physics.matter()?, clip.local_time(moment));
        Some(if kind.is_gas() {
            Matter::Gas {
                flow: clip.smoke_at(moment)?,
                look: gas_look(kind, physics, local),
            }
        } else {
            Matter::Grains {
                flow: clip.flow_at(moment)?,
                look: look_of(kind, physics, local),
            }
        })
    }
}

fn gas_look(kind: MatterKind, physics: &Physics, local: Time) -> GasLook {
    let share = |knob| physics.number_at(knob, local) / 100.0;
    let tint = physics.tint_at(local);
    let (smoke, flame) = if kind == MatterKind::Fire {
        let [red, green, blue, bright] = tint;
        let fumes = physics.color_at(Knob::FumeTint, local);
        (fumes, [red, green, blue, bright * share(Knob::Glow)])
    } else {
        (tint, [0.0; 4])
    };
    GasLook {
        smoke,
        flame,
        thickness: share(Knob::Veil),
        shading: share(Knob::Relief),
    }
}

fn look_of(kind: MatterKind, physics: &Physics, local: Time) -> MatterLook {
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
    MatterLook {
        texture,
        color: physics.tint_at(local),
        shine: if kind.is_grainy() {
            0.0
        } else {
            share(Knob::Shine)
        },
    }
}
