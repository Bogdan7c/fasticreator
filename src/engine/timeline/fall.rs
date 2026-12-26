//! Клип, который ведёт физика, на языке движка: откуда видеокарте взять его позу. Самих мест здесь нет.
use crate::{
    engine::{plan::track::PlaybackClip, solids::Posed, to_project_time},
    model::{
        clip_style::ClipStyle,
        mask::MaskVector,
        physics::{LinkKind, PhysicsKnob},
        time::Time,
    },
};
use media_engine::timeline::{BentLine, Coils, Fall, FallLook, FallSource, Moment};
use std::sync::Arc;

#[derive(Debug)]
struct Falling(PlaybackClip);

/// `None` — физики в монтаже нет или она клипа не касается.
pub(super) fn source_of(clip: &PlaybackClip) -> Option<Arc<dyn FallSource>> {
    let may_fall = clip.bodies().is_some() || clip.belongs_to_another();
    may_fall.then(|| Arc::new(Falling(clip.clone())) as Arc<dyn FallSource>)
}

impl FallSource for Falling {
    fn fall_at(&self, at: Moment<'_>) -> Option<Fall> {
        let clip = self.0.worn_at(at);
        let moment = to_project_time(at.at);
        if clip.tether().is_some() {
            return line_of(&clip, moment);
        }
        if clip.is_limp() && !clip.falls_apart() && clip.is_let_go_at(moment) {
            let Posed { posture, pace } = clip.posture_at(moment)?;
            let shading = clip.physics().map_or(0.0, |physics| {
                physics.number_at(PhysicsKnob::Shading, clip.local_time(moment))
            });
            // У мягкого складок нет: оно мнётся в плоскости кадра.
            let shading = if clip.is_cloth() {
                shading / 100.0
            } else {
                0.0
            };
            let look = FallLook::Bent { posture, shading };
            return Some(Fall { look, pace });
        }
        let Posed { posture, pace } = clip.carrier_posture_at(moment)?;
        // Тело клипа, который не распался, у своей позы одно.
        let look = FallLook::Rigid { posture, part: 0 };
        Some(Fall { look, pace })
    }
}

fn line_of(clip: &PlaybackClip, at: Time) -> Option<Fall> {
    let Posed { posture, pace } = clip.line_posture_at(at)?;
    let coils = match clip.tether()? {
        LinkKind::Rope => None,
        LinkKind::Spring => {
            let physics = clip.physics()?;
            let number = |knob| physics.number_at(knob, clip.local_time(at));
            Some(Coils {
                count: number(PhysicsKnob::Coils).max(0.0) as u32,
                width: number(PhysicsKnob::CoilWidth),
            })
        }
    };
    let look = FallLook::Line(BentLine {
        posture,
        to_clip: to_clip(&clip.shown_style_at(at))?,
        coils,
    });
    Some(Fall { look, pace })
}

/// Перевод точки кадра в точку клипа. `None` — клип сжат в точку, и места в нём не различить.
fn to_clip(style: &ClipStyle) -> Option<[[f32; 3]; 2]> {
    /// Чем дальше пробные точки, тем меньше значит округление.
    const FAR: f32 = 1000.0;
    let [origin, right, below] =
        [[0.0, 0.0], [FAR, 0.0], [0.0, FAR]].map(|[x, y]| style.untouched(MaskVector::new(x, y)));
    let across = right.minus(origin).times(1.0 / FAR);
    let down = below.minus(origin).times(1.0 / FAR);
    let is_known = [origin, across, down].iter().all(|place| place.is_finite());
    is_known.then_some([[across.x, down.x, origin.x], [across.y, down.y, origin.y]])
}
