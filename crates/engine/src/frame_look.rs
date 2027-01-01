//! Другие виды того же монтажа: без правок клипа или одно место, на которое правка действует.
//!
//! Виды нужны приборам и сравнению. Документ о них не знает.
use super::{
    cutouts::Footage,
    effects::Around,
    masks::{Moment, masked_effect, masks_at},
    plan::track::PlaybackClip,
    timeline::{clip_effects, to_media_time, to_project_time},
};
use crate::model::{
    creative::{EffectInstance, EffectStack, FolderOrder},
    ids::{ClipId, EffectId},
    mask::{MaskShape, MaskStack},
    project::{ClipContent, Project},
};
use media_engine::timeline::{EffectSource, Effects, MaskedEffect, VideoEffect};
use property::Id;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FrameLook {
    /// Как есть.
    #[default]
    Finished,
    /// Без этих правок.
    WithoutEffects(Vec<(ClipId, EffectId)>),
    /// Клипы без единой правки.
    Bare(Vec<ClipId>),
    /// Место, на которое действует правка: белое на чёрном. Без правки — весь клип.
    Reach(Vec<(ClipId, Option<EffectId>)>),
    /// Клип таким, каким его видит инструмент открытой правки.
    ToolInput(ToolInput),
    /// Клип со всеми своими правками, но без слоёв коррекции над ним.
    WithoutLayers(Vec<ClipId>),
}

/// Что видит инструмент: до него сработали прежние правки клипа и прежние ручки его собственной.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolInput {
    pub clip: ClipId,
    /// `None` — правки на клипе ещё нет, и ляжет она первой.
    pub effect: Option<EffectId>,
    pub not_yet_applied: Unapplied,
    /// Слои коррекции над клипом: они работают позже.
    pub layers_above: Vec<ClipId>,
}

/// Что от самой правки к этому времени ещё не сработало.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unapplied {
    /// Правка целиком: так картинку видит её маска.
    WholeEffect,
    /// Эти ручки.
    Knobs(Vec<Id>),
    /// Сработало всё, и там, где велят её маски: картинка сразу после правки.
    Nothing,
}

impl FrameLook {
    /// План сам по себе, без слоёв коррекции над ним: по нему подгоняют цвет. С ними общий слой над обоими планами сработал бы дважды: сначала внутри подгонки, потом сам.
    /// `before` — правка, до которой на него смотрят: прежнюю подгонку заменяют, и в счёт она не идёт.
    pub fn shot_itself(document: &Project, clip: ClipId, before: Option<EffectId>) -> Self {
        match before {
            Some(effect) => {
                let not_yet_applied = Unapplied::WholeEffect;
                Self::ToolInput(ToolInput::new(
                    document,
                    clip,
                    Some(effect),
                    not_yet_applied,
                ))
            }
            None => Self::WithoutLayers(layers_above(document, clip)),
        }
    }

    /// Отличается ли вид от самого кадра хоть чем-нибудь.
    pub fn is_different(&self) -> bool {
        match self {
            Self::Finished => false,
            Self::WithoutEffects(effects) => !effects.is_empty(),
            Self::Bare(clips) | Self::WithoutLayers(clips) => !clips.is_empty(),
            Self::Reach(_) | Self::ToolInput(_) => true,
        }
    }

    /// Эффекты клипа в этом виде.
    pub(super) fn effects(
        &self,
        clip: &PlaybackClip,
        footage: Option<Footage>,
        around: &Around,
    ) -> Effects<MaskedEffect> {
        let around = around.clone();
        match self {
            Self::Finished => clip_effects(
                clip,
                footage,
                Arc::new(move |effect: &EffectInstance, at: &Moment<'_>| {
                    masked_effect(effect, at, &around)
                }),
            ),
            Self::WithoutEffects(removed) => {
                let own = removed.iter().filter(|(owner, _)| *owner == clip.id());
                let removed: Vec<_> = own.map(|(_, effect)| *effect).collect();
                clip_effects(
                    clip,
                    footage,
                    Arc::new(move |effect: &EffectInstance, at: &Moment<'_>| {
                        let is_shown = !removed.contains(&effect.id());
                        is_shown
                            .then(|| masked_effect(effect, at, &around))
                            .flatten()
                    }),
                )
            }
            Self::Bare(clips) | Self::WithoutLayers(clips) if clips.contains(&clip.id()) => {
                Effects::Constant(Vec::new())
            }
            Self::Bare(_) | Self::WithoutLayers(_) => {
                Self::Finished.effects(clip, footage, &around)
            }
            Self::Reach(places) => reach(clip, footage, places, around),
            Self::ToolInput(tool) if tool.layers_above.contains(&clip.id()) => {
                Effects::Constant(Vec::new())
            }
            Self::ToolInput(tool) if tool.clip == clip.id() => tool.effects(clip, footage, around),
            Self::ToolInput(_) => Self::Finished.effects(clip, footage, &around),
        }
    }
}

impl ToolInput {
    pub fn new(
        document: &Project,
        clip: ClipId,
        effect: Option<EffectId>,
        not_yet_applied: Unapplied,
    ) -> Self {
        Self {
            clip,
            effect,
            not_yet_applied,
            layers_above: layers_above(document, clip),
        }
    }

    fn effects(
        &self,
        clip: &PlaybackClip,
        footage: Option<Footage>,
        around: Around,
    ) -> Effects<MaskedEffect> {
        let stack = clip.effects();
        let instances = stack.instances();
        let place = instances.iter().position(|it| Some(it.id()) == self.effect);
        let Some(place) = place else {
            return Effects::Constant(Vec::new());
        };
        let own = self.unfinished(&instances[place]).map(Arc::new);
        let earlier = earlier_than(stack, place);
        let is_whole = self.not_yet_applied == Unapplied::Nothing;
        let own_id = self.effect;
        clip_effects(
            clip,
            footage,
            Arc::new(move |effect: &EffectInstance, at: &Moment<'_>| {
                if is_whole && Some(effect.id()) == own_id {
                    return masked_effect(effect, at, &around);
                }
                if let Some(own) = own.as_ref().filter(|own| own.id() == effect.id()) {
                    // Вся картинка, а не только место под маской: взяться можно и рядом с ней.
                    return masked_effect(own, at, &around).map(|own| MaskedEffect {
                        masks: Vec::new(),
                        ..own
                    });
                }
                let is_earlier = earlier.contains(&effect.id());
                is_earlier
                    .then(|| masked_effect(effect, at, &around))
                    .flatten()
            }),
        )
    }

    /// Правка, у которой сработали только ручки до инструмента. `None` — не сработала ни одна.
    fn unfinished(&self, instance: &EffectInstance) -> Option<EffectInstance> {
        let Unapplied::Knobs(waiting) = &self.not_yet_applied else {
            return None;
        };
        let mut unfinished = instance.clone();
        for knob in instance.kind().knobs() {
            if waiting.contains(&knob.id()) {
                unfinished.hold_still(knob.id(), &knob.default());
            }
        }
        Some(unfinished)
    }
}

/// Слои коррекции на дорожках выше клипа.
pub fn layers_above(document: &Project, clip: ClipId) -> Vec<ClipId> {
    // Верхняя дорожка в списке первая.
    let tracks = document.tracks().iter();
    let above = tracks.take_while(|track| track.clip(clip).is_none());
    above
        .flat_map(|track| track.clips())
        .filter(|clip| matches!(clip.content(), ClipContent::Adjustment))
        .map(|clip| clip.id())
        .collect()
}

/// Правки, которые сработали раньше той, что стоит на месте `place`.
fn earlier_than(stack: &EffectStack, place: usize) -> Vec<EffectId> {
    let instances = stack.instances();
    let own = &instances[place];
    // Правки в папке «рядом» друг друга не видят: каждая берёт картинку до папки.
    let is_beside = |other: &EffectInstance| {
        let folder = own.folder().and_then(|folder| stack.folder(folder));
        folder.is_some_and(|folder| folder.order == FolderOrder::SideBySide)
            && other.folder() == own.folder()
    };
    let earlier = instances[..place].iter().filter(|other| !is_beside(other));
    earlier.map(EffectInstance::id).collect()
}

/// Чужой клип чёрный: он закрывает то, что под ним. Чужой слой коррекции ничего не закрывает.
fn reach(
    clip: &PlaybackClip,
    footage: Option<Footage>,
    places: &[(ClipId, Option<EffectId>)],
    around: Around,
) -> Effects<MaskedEffect> {
    let Some((_, effect)) = places.iter().find(|(owner, _)| *owner == clip.id()) else {
        let covers = !matches!(clip.content(), ClipContent::Adjustment);
        let cover = covers.then(|| VideoEffect::Stencil(0.0).into());
        return Effects::Constant(cover.into_iter().collect());
    };
    let stack = clip.effects();
    let place = effect.and_then(|effect| {
        let mut instances = stack.instances().iter();
        instances.position(|it| it.id() == effect)
    });
    let Some(place) = place else {
        // Правки ещё нет: её место — весь клип.
        return Effects::Constant(vec![VideoEffect::Stencil(1.0).into()]);
    };
    let masks = stack.instances()[place].masks();
    // Прежние правки нужны только маске по цвету: она ищет своё место на их картинке.
    let earlier = if masks
        .masks()
        .iter()
        .any(|it| it.shape() == MaskShape::Color)
    {
        earlier_than(stack, place)
    } else {
        Vec::new()
    };
    let place = Reach {
        clip: clip.clone(),
        masks: masks.clone(),
        footage: footage.clone(),
        before: clip_effects(
            clip,
            footage.clone(),
            Arc::new(move |effect: &EffectInstance, at: &Moment<'_>| {
                let is_earlier = earlier.contains(&effect.id());
                is_earlier
                    .then(|| masked_effect(effect, at, &around))
                    .flatten()
            }),
        ),
    };
    if place.masks.changes_over_time() || matches!(place.before, Effects::Animated(_)) {
        Effects::Animated(Arc::new(place))
    } else {
        Effects::Constant(place.effects_at(to_media_time(place.clip.timeline().start()).into()))
    }
}

/// Белое пятно в границах масок. Включена ли сама правка, не важно: место у неё есть и так.
#[derive(Debug)]
struct Reach {
    clip: PlaybackClip,
    footage: Option<Footage>,
    masks: MaskStack,
    /// Что маски увидят под собой.
    before: Effects<MaskedEffect>,
}

impl EffectSource<MaskedEffect> for Reach {
    fn effects_at(&self, at: media_engine::timeline::Moment<'_>) -> Vec<MaskedEffect> {
        let moment = Moment::new(&self.clip, to_project_time(at.at), self.footage.as_ref());
        let mut effects = self.before.at(at).into_owned();
        effects.push(MaskedEffect {
            effect: VideoEffect::Stencil(1.0),
            masks: masks_at(&self.masks, &moment),
            origin: None,
        });
        effects
    }
}

#[cfg(test)]
#[path = "frame_look_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tool_input_tests.rs"]
mod tool_input_tests;

#[cfg(test)]
#[path = "color_match_tests.rs"]
mod color_match_tests;
