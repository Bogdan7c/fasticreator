//! Другие виды того же монтажа: без правок клипа или одно место, на которое правка действует.
//!
//! Виды нужны приборам и сравнению. Документ о них не знает.
use super::{
    effect_permits::EffectPermits,
    masks::{masked_effect, masks_at},
    plan::track::PlaybackClip,
    timeline::{clip_effects, to_project_time},
};
use crate::model::{
    creative::EffectInstance,
    ids::{ClipId, EffectId},
    mask::MaskStack,
    project::ClipContent,
    time::Time,
};
use color::{Domain, Lut, LutError, LutInput, RawStage};
use media_engine::{
    time::MediaTime,
    timeline::{EffectSource, Effects, MaskedEffect, VideoEffect},
};
use std::sync::{Arc, LazyLock};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum FrameLook {
    /// Как есть.
    #[default]
    Finished,
    /// Без этих правок.
    WithoutEffects(Vec<(ClipId, EffectId)>),
    /// Клипы без единой правки.
    Bare(Vec<ClipId>),
    /// Место, на которое действует правка: белое на чёрном. Без правки — весь клип.
    Reach(Vec<(ClipId, Option<EffectId>)>),
}

impl FrameLook {
    /// Отличается ли вид от самого кадра хоть чем-нибудь.
    pub(crate) fn is_different(&self) -> bool {
        match self {
            Self::Finished => false,
            Self::WithoutEffects(effects) => !effects.is_empty(),
            Self::Bare(clips) => !clips.is_empty(),
            Self::Reach(_) => true,
        }
    }

    /// Эффекты клипа в этом виде.
    pub(super) fn effects(
        &self,
        clip: &PlaybackClip,
        permits: &EffectPermits,
    ) -> Effects<MaskedEffect> {
        let permits = permits.clone();
        match self {
            Self::Finished => clip_effects(
                clip,
                Arc::new(move |effect: &EffectInstance, at| masked_effect(effect, at, &permits)),
            ),
            Self::WithoutEffects(removed) => {
                let own = removed.iter().filter(|(owner, _)| *owner == clip.id());
                let removed: Vec<_> = own.map(|(_, effect)| *effect).collect();
                clip_effects(
                    clip,
                    Arc::new(move |effect: &EffectInstance, at| {
                        let is_shown = !removed.contains(&effect.id());
                        is_shown
                            .then(|| masked_effect(effect, at, &permits))
                            .flatten()
                    }),
                )
            }
            Self::Bare(clips) if clips.contains(&clip.id()) => Effects::Constant(Vec::new()),
            Self::Bare(_) => Self::Finished.effects(clip, &permits),
            Self::Reach(places) => reach(clip, places),
        }
    }
}

/// Чужой клип чёрный: он закрывает то, что под ним. Чужой слой коррекции ничего не закрывает.
fn reach(clip: &PlaybackClip, places: &[(ClipId, Option<EffectId>)]) -> Effects<MaskedEffect> {
    let Some((_, effect)) = places.iter().find(|(owner, _)| *owner == clip.id()) else {
        let covers = !matches!(clip.content(), ClipContent::Adjustment);
        let cover = covers.then(|| flood(&BLACK, Vec::new())).flatten();
        return Effects::Constant(cover.into_iter().collect());
    };
    let instance = effect.and_then(|effect| clip.effects().instance(effect));
    let place = Reach {
        clip: clip.clone(),
        masks: instance.map_or_else(MaskStack::default, |effect| effect.masks().clone()),
    };
    if place.masks.is_animated() {
        Effects::Animated(Arc::new(place))
    } else {
        Effects::Constant(place.at(Time::ZERO))
    }
}

/// Белое пятно в границах масок.
#[derive(Debug)]
struct Reach {
    clip: PlaybackClip,
    masks: MaskStack,
}

impl Reach {
    fn at(&self, local: Time) -> Vec<MaskedEffect> {
        let place = masks_at(&self.masks, local);
        let layers = [flood(&BLACK, Vec::new()), flood(&WHITE, place)];
        layers.into_iter().flatten().collect()
    }
}

impl EffectSource<MaskedEffect> for Reach {
    fn effects_at(&self, at: MediaTime) -> Vec<MaskedEffect> {
        self.at(self.clip.local_time(to_project_time(at)))
    }
}

type Flood = LazyLock<Result<Arc<Lut>, LutError>>;

static BLACK: Flood = LazyLock::new(|| one_color("black", 0.0));
static WHITE: Flood = LazyLock::new(|| one_color("white", 1.0));

/// Таблица, у которой на всё один ответ.
fn one_color(name: &str, level: f32) -> Result<Arc<Lut>, LutError> {
    let curve = RawStage {
        side: 2,
        domain: Domain::UNIT,
        colors: vec![[level; 3]; 2],
    };
    Lut::new(name.to_owned(), Some(curve), None).map(Arc::new)
}

/// Заливка одним цветом. Прозрачное остаётся прозрачным.
fn flood(table: &Flood, masks: Vec<media_engine::timeline::Mask>) -> Option<MaskedEffect> {
    match &**table {
        Ok(table) => Some(MaskedEffect {
            effect: VideoEffect::Lut {
                table: table.clone(),
                input: LutInput::Screen,
                strength: 1.0,
            },
            masks,
        }),
        Err(error) => {
            eprintln!("Frame look: {error:?}");
            None
        }
    }
}

#[cfg(test)]
#[path = "frame_look_tests.rs"]
mod tests;
