//! Движения клипа для движка: вид всей картинки, её размытие и переходы на свободных краях.
//!
//! Позу считает модель. Буквы титра двигает [`super::titles`].
use super::{
    effect_permits::EffectPermits,
    effects,
    plan::track::{PlaybackClip, PlaybackTrack},
    timeline::{to_media_time, to_project_time},
};
use crate::model::{
    creative::EffectKind,
    effects::BuiltInEffect,
    motion::{Crowd, Edge, MotionKind, Pose},
};
use media_engine::{
    time::{MediaRange, MediaTime},
    timeline::{
        Crop, EffectSource, Effects, MaskedEffect, Sides, Transition, VeilSight, VideoEffect,
        VisualStyle,
    },
};
use property::{Id, KnobValue};
use std::sync::Arc;

/// Вид клипа в момент `at` вместе со всеми движениями.
pub(super) fn look_at(clip: &PlaybackClip, at: MediaTime) -> VisualStyle {
    let shown_at = to_project_time(at);
    let look = clip.posed_look_at(shown_at);
    // Буквы, которые падают порознь, стоят в кадре сами: место клипа уже в их позах.
    let is_whole = !clip.falls_apart();
    let crop = look.style.crop();
    let [scale_x, scale_y] = look
        .scale
        .map(|side| if is_whole { f64::from(side) } else { 1.0 });
    let place = |value: f32| if is_whole { f64::from(value) } else { 0.0 };
    VisualStyle {
        scale_x,
        scale_y,
        offset_x: place(look.middle.x),
        offset_y: place(look.middle.y),
        rotation_degrees: place(look.style.rotation),
        opacity: f64::from(look.opacity),
        crop: Crop {
            left: f64::from(crop.left()),
            top: f64::from(crop.top()),
            right: f64::from(crop.right()),
            bottom: f64::from(crop.bottom()),
        },
        laid: clip.laid_at(shown_at),
        veil: clip.watched_at(shown_at).map(|sight| VeilSight {
            moment: to_media_time(sight.moment),
            on_frame: sight.corners.into(),
            hides: sight.goes_behind,
            settles: sight.matches_footage,
        }),
    }
}

/// Добавляет к эффектам клипа размытие, если его просит движение. Это то же размытие, что в
/// каталоге, поэтому второго способа размывать картинку в движке нет.
pub(super) fn with_blur(
    effects: Effects<MaskedEffect>,
    clip: &PlaybackClip,
    permits: &EffectPermits,
) -> Effects<MaskedEffect> {
    // Копии по очереди не размываются: картинка у них одна на всех.
    let mut whole = clip
        .motions()
        .active()
        .filter(|motion| clip.crowd() == Crowd::Alone || !motion.kind().goes_by_copies());
    let blurs = whole.any(
        |motion| matches!(motion.kind(), MotionKind::Move { movement, .. } if movement.pose.blur > 0.0),
    );
    // Титр размывает буквы сам.
    if !blurs || !clip.moves_as_picture() {
        return effects;
    }
    Effects::Animated(Arc::new(Blurred {
        own: effects,
        clip: clip.clone(),
        permits: permits.clone(),
    }))
}

#[derive(Debug)]
struct Blurred {
    own: Effects<MaskedEffect>,
    clip: PlaybackClip,
    permits: EffectPermits,
}

impl EffectSource<MaskedEffect> for Blurred {
    /// Размытие стоит в списке всё время, даже нулевое: набор эффектов от момента не зависит.
    fn effects_at(&self, at: media_engine::timeline::Moment<'_>) -> Vec<MaskedEffect> {
        let mut effects = self.own.at(at).into_owned();
        let clip = self.clip.worn_at(at);
        effects.extend(self.blur(clip.pose_at(to_project_time(at.at))));
        effects
    }
}

impl Blurred {
    fn blur(&self, pose: Pose) -> Option<MaskedEffect> {
        let radius = pose.blur / 100.0 * self.clip.project_frame().height() as f32;
        let EffectKind::Catalog(settings) = EffectKind::from(BuiltInEffect::GaussianBlur) else {
            return None;
        };
        let radius_knob = Id::new("radius")?;
        let settings = settings.with_value(radius_knob, &KnobValue::Number(radius))?;
        let cost = self.permits.cost(settings.effect())?;
        Some(MaskedEffect {
            effect: VideoEffect::Catalog {
                settings,
                cost,
                head_start: MediaTime::ZERO,
                // Движение прошлого не помнит: в любой момент оно видно сразу.
                past: None,
            },
            masks: Vec::new(),
            origin: None,
        })
    }
}

/// Переходы из каталога, которые стоят на свободных краях клипов дорожки.
pub(super) fn edge_transitions(
    track: &PlaybackTrack,
    is_shown: &dyn Fn(&&PlaybackClip) -> bool,
    permits: &EffectPermits,
) -> Vec<Transition> {
    let shown = track.clips().iter().filter(|clip| is_shown(clip));
    let edges = shown.flat_map(|clip| Edge::BOTH.map(|edge| (clip, edge)));
    let found = edges.filter_map(|(clip, edge)| {
        let timeline = clip.timeline();
        let (effect, length) = clip.motions().join_at(edge, timeline.duration())?;
        // Отсутствующий или ещё не проверенный переход хранится в проекте, но здесь его нет:
        // виден сам клип.
        let (settings, cost) = effects::transition(effect, permits)?;
        // У показа под мышью движение опережает плеер: его отрезок сдвинут навстречу.
        let ahead = clip.motions().ahead().ticks();
        let [start, end] = [timeline.start(), timeline.end()].map(|at| at.ticks() - ahead);
        let (sides, from, to) = match edge {
            Edge::In => {
                let sides = Sides::Entrance(clip.id().value());
                (sides, start, start + length.ticks())
            }
            Edge::Out => {
                let sides = Sides::Exit(clip.id().value());
                (sides, end - length.ticks(), end)
            }
        };
        Some(Transition {
            sides,
            range: MediaRange::new(MediaTime::from_ticks(from), MediaTime::from_ticks(to)),
            settings,
            cost,
        })
    });
    found.collect()
}
