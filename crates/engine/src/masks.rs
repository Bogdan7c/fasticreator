//! Перевод масок и режимов наложения документа в язык движка.
use super::{
    cutouts::Footage,
    effects::{self, Around},
    plan::track::PlaybackClip,
    timeline::to_project_time,
};
use crate::model::{
    blend::BlendMode as DocumentBlend,
    creative::EffectInstance,
    mask::{
        Contour, Mask, MaskAnchor as DocumentAnchor, MaskLook, MaskOperation as DocumentOperation,
        MaskParameter, MaskShape as DocumentShape, MaskStack, MaskValues, MaskVector,
    },
    time::Time,
};
use media_engine::{
    color_range::ColorRange,
    timeline::{
        self as engine, BlendMode, EffectSource, Effects, MaskAnchor, MaskOperation, MaskShape,
        MaskedEffect,
    },
};
use std::sync::Arc;

/// Момент, в который спрашивают вид клипа.
pub(super) struct Moment<'clip> {
    pub(super) clip: &'clip PlaybackClip,
    /// Время монтажа. В переходе оно бывает и за краями клипа.
    pub(super) shown: Time,
    /// Время от начала клипа, не дальше его краёв: по нему идут ключи.
    pub(super) local: Time,
    /// Из чего вырезать предметы. `None` — у клипа нет своего файла.
    footage: Option<&'clip Footage>,
}

impl<'clip> Moment<'clip> {
    pub(super) fn new(
        clip: &'clip PlaybackClip,
        shown: Time,
        footage: Option<&'clip Footage>,
    ) -> Self {
        Self {
            clip,
            shown,
            local: clip.local_time(shown),
            footage,
        }
    }

    pub(super) fn start_of(clip: &'clip PlaybackClip, footage: Option<&'clip Footage>) -> Self {
        Self::new(clip, clip.timeline().start(), footage)
    }
}

/// Эффект изображения вместе с его масками.
pub(super) fn masked_effect(
    instance: &EffectInstance,
    at: &Moment<'_>,
    around: &Around,
) -> Option<MaskedEffect> {
    let effect = match instance.ripples() {
        Some(own) => effects::ripples(instance.id(), &own, at),
        None => effects::video_effect(instance, at, around)?,
    };
    Some(MaskedEffect {
        effect,
        masks: masks_at(instance.masks(), at),
        origin: Some(instance.id().value()),
    })
}

/// Маски самого клипа.
pub(super) fn clip_masks(clip: &PlaybackClip, footage: Option<Footage>) -> Effects<engine::Mask> {
    masks_of(clip, clip.masks(), |clip| clip.masks(), footage)
}

/// Форма, которую клип показывает другим.
pub(super) fn silhouette(clip: &PlaybackClip, footage: Option<Footage>) -> Effects<engine::Mask> {
    masks_of(clip, clip.silhouette(), |clip| clip.silhouette(), footage)
}

/// `stack_of` находит ту же стопку у этого же клипа в другой момент.
fn masks_of(
    clip: &PlaybackClip,
    stack: &MaskStack,
    stack_of: StackOf,
    footage: Option<Footage>,
) -> Effects<engine::Mask> {
    if stack.changes_over_time() || clip.changes_from_outside() {
        let clip = clip.clone();
        Effects::Animated(Arc::new(AnimatedMasks {
            clip,
            stack_of,
            footage,
        }))
    } else {
        Effects::Constant(masks_at(stack, &Moment::start_of(clip, footage.as_ref())))
    }
}

type StackOf = fn(&PlaybackClip) -> &MaskStack;

/// Маски клипа, которые меняются со временем. Кривые считает модель.
#[derive(Debug)]
struct AnimatedMasks {
    clip: PlaybackClip,
    stack_of: StackOf,
    footage: Option<Footage>,
}

impl EffectSource<engine::Mask> for AnimatedMasks {
    fn effects_at(&self, at: media_engine::timeline::Moment<'_>) -> Vec<engine::Mask> {
        let clip = self.clip.worn_at(at);
        let moment = Moment::new(&clip, to_project_time(at.at), self.footage.as_ref());
        masks_at((self.stack_of)(&clip), &moment)
    }
}

/// Включённые маски там, где их видно.
pub(super) fn masks_at(stack: &MaskStack, at: &Moment<'_>) -> Vec<engine::Mask> {
    let enabled = stack.masks().iter().filter(|mask| mask.settings().enabled);
    enabled
        .filter_map(|mask: &Mask| engine_mask(&at.clip.shown_mask_at(mask, at.shown), at.footage))
        .collect()
}

/// `None` — вырезать предмет не из чего: файл клипа пропал.
fn engine_mask(look: &MaskLook, footage: Option<&Footage>) -> Option<engine::Mask> {
    let value = |parameter| f64::from(look.values.get(parameter));
    let share = |parameter| value(parameter) / 100.0;
    let size = || [value(MaskParameter::Width), value(MaskParameter::Height)];
    Some(engine::Mask {
        shape: match look.shape {
            DocumentShape::Object => {
                MaskShape::Object(footage?.cut_out(look.object.as_ref()?, &look.values)?)
            }
            DocumentShape::Ellipse => MaskShape::Ellipse { size: size() },
            DocumentShape::Rectangle => MaskShape::Rectangle {
                size: size(),
                roundness: share(MaskParameter::Roundness),
            },
            DocumentShape::Line => MaskShape::Line,
            DocumentShape::Contour => {
                MaskShape::Contour(contour_points(&look.contour, share(MaskParameter::Scale)))
            }
            DocumentShape::Color => MaskShape::Color(color_range(&look.values)),
        },
        operation: match look.settings.operation {
            DocumentOperation::Add => MaskOperation::Add,
            DocumentOperation::Subtract => MaskOperation::Subtract,
            DocumentOperation::Intersect => MaskOperation::Intersect,
        },
        anchor: match look.settings.anchor {
            DocumentAnchor::Clip => MaskAnchor::Clip,
            DocumentAnchor::Frame => MaskAnchor::Frame,
        },
        center: [
            value(MaskParameter::PositionX),
            value(MaskParameter::PositionY),
        ],
        rotation_degrees: value(MaskParameter::Rotation),
        feather: value(MaskParameter::Feather),
        expansion: value(MaskParameter::Expansion),
        opacity: share(MaskParameter::Opacity),
        presence: f64::from(look.presence),
        inverted: look.settings.inverted,
    })
}

/// Диапазон маски по цвету: у документа проценты, у движка доли.
pub(crate) fn color_range(values: &MaskValues) -> ColorRange {
    let share = |parameter| values.get(parameter) / 100.0;
    ColorRange {
        hue_degrees: values.get(MaskParameter::Hue),
        hue_width: values.get(MaskParameter::HueWidth),
        saturation: [
            share(MaskParameter::SaturationFrom),
            share(MaskParameter::SaturationTo),
        ],
        brightness: [
            share(MaskParameter::BrightnessFrom),
            share(MaskParameter::BrightnessTo),
        ],
        softness: share(MaskParameter::Softness),
    }
}

fn contour_points(contour: &Contour, scale: f64) -> Vec<engine::ContourPoint> {
    let pair = |vector: MaskVector| [vector.x, vector.y].map(|part| f64::from(part) * scale);
    let points = contour.points().iter();
    points
        .map(|point| engine::ContourPoint {
            position: pair(point.position),
            handle_in: pair(point.handle_in),
            handle_out: pair(point.handle_out),
        })
        .collect()
}

pub(super) const fn blend_mode(mode: DocumentBlend) -> BlendMode {
    match mode {
        DocumentBlend::Normal => BlendMode::Normal,
        DocumentBlend::Darken => BlendMode::Darken,
        DocumentBlend::Multiply => BlendMode::Multiply,
        DocumentBlend::ColorBurn => BlendMode::ColorBurn,
        DocumentBlend::Lighten => BlendMode::Lighten,
        DocumentBlend::Screen => BlendMode::Screen,
        DocumentBlend::Add => BlendMode::Add,
        DocumentBlend::ColorDodge => BlendMode::ColorDodge,
        DocumentBlend::Overlay => BlendMode::Overlay,
        DocumentBlend::SoftLight => BlendMode::SoftLight,
        DocumentBlend::HardLight => BlendMode::HardLight,
        DocumentBlend::Difference => BlendMode::Difference,
    }
}
