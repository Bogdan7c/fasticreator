//! Перевод масок и режимов наложения документа в язык движка.
use super::{
    effect_permits::EffectPermits, effects, plan::track::PlaybackClip, timeline::to_project_time,
};
use crate::model::{
    blend::BlendMode as DocumentBlend,
    creative::EffectInstance,
    mask::{
        Contour, Mask, MaskAnchor as DocumentAnchor, MaskLook, MaskOperation as DocumentOperation,
        MaskParameter, MaskShape as DocumentShape, MaskStack, MaskVector,
    },
    time::Time,
};
use media_engine::{
    time::MediaTime,
    timeline::{
        self as engine, BlendMode, EffectSource, Effects, MaskAnchor, MaskOperation, MaskShape,
        MaskedEffect,
    },
};
use std::sync::Arc;

/// Эффект изображения вместе с его масками в момент `at` от начала клипа.
pub(super) fn masked_effect(
    instance: &EffectInstance,
    at: Time,
    permits: &EffectPermits,
) -> Option<MaskedEffect> {
    Some(MaskedEffect {
        effect: effects::video_effect(instance, at, permits)?,
        masks: masks_at(instance.masks(), at),
    })
}

pub(super) fn clip_masks(clip: &PlaybackClip) -> Effects<engine::Mask> {
    if clip.masks().is_animated() {
        Effects::Animated(Arc::new(AnimatedMasks(clip.clone())))
    } else {
        Effects::Constant(masks_at(clip.masks(), Time::ZERO))
    }
}

/// Маски клипа, которые меняются со временем. Кривые считает модель.
#[derive(Debug)]
struct AnimatedMasks(PlaybackClip);

impl EffectSource<engine::Mask> for AnimatedMasks {
    fn effects_at(&self, at: MediaTime) -> Vec<engine::Mask> {
        masks_at(self.0.masks(), self.0.local_time(to_project_time(at)))
    }
}

/// Включённые маски в момент `at` от начала клипа.
pub(super) fn masks_at(stack: &MaskStack, at: Time) -> Vec<engine::Mask> {
    let enabled = stack.masks().iter().filter(|mask| mask.settings().enabled);
    enabled
        .map(|mask: &Mask| engine_mask(&mask.look_at(at)))
        .collect()
}

fn engine_mask(look: &MaskLook) -> engine::Mask {
    let value = |parameter| f64::from(look.values.get(parameter));
    let share = |parameter| value(parameter) / 100.0;
    let size = || [value(MaskParameter::Width), value(MaskParameter::Height)];
    engine::Mask {
        shape: match look.shape {
            DocumentShape::Ellipse => MaskShape::Ellipse { size: size() },
            DocumentShape::Rectangle => MaskShape::Rectangle {
                size: size(),
                roundness: share(MaskParameter::Roundness),
            },
            DocumentShape::Line => MaskShape::Line,
            DocumentShape::Contour => {
                MaskShape::Contour(contour_points(&look.contour, share(MaskParameter::Scale)))
            }
        },
        operation: match look.settings.operation {
            DocumentOperation::Add => MaskOperation::Add,
            DocumentOperation::Subtract => MaskOperation::Subtract,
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
        inverted: look.settings.inverted,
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
