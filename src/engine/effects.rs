//! Перевод эффектов и переходов документа в язык движка: проценты и градусы — в его единицы.

use super::{effect_permits::EffectPermits, timeline::to_media_time};
use crate::model::{
    creative::{EffectInstance, EffectKind},
    effects::{BuiltInEffect, BuiltInTransition},
    time::Time,
};
use effect_catalog::Settings;
use media_engine::timeline::{AudioEffect, TransitionKind, VideoEffect};

/// Числовая ручка эффекта в момент `at` от начала клипа.
fn number(instance: &EffectInstance, name: &str, at: Time) -> f64 {
    let mut knobs = instance.kind().knobs().iter();
    let knob = knobs.find(|knob| knob.id().as_str() == name);
    let value = knob.and_then(|knob| instance.value_at(knob.id(), at)?.number());
    debug_assert!(value.is_some(), "у эффекта нет числа {name}");
    f64::from(value.unwrap_or_default())
}

/// Эффект, который движок знает по имени.
fn built_in(settings: &Settings) -> Option<BuiltInEffect> {
    BuiltInEffect::from_key(settings.effect().id().as_str())
}

/// Эффект изображения в момент `at` от начала клипа. `None` — эффект звуковой или неизвестный
/// этой версии либо ещё не проверен; от момента это не зависит.
pub(super) fn video_effect(
    instance: &EffectInstance,
    at: Time,
    permits: &EffectPermits,
) -> Option<VideoEffect> {
    match instance.kind() {
        EffectKind::Catalog(settings) => {
            // Картинку меняют проходы; звуковой эффект описан без них.
            let draws = !settings.effect().passes().is_empty();
            draws.then(|| {
                let cost = permits.cost(settings.effect())?;
                let settings = instance.settings_at(at)?;
                Some(VideoEffect::Catalog {
                    settings,
                    cost,
                    head_start: to_media_time(instance.head_start()),
                })
            })?
        }
        EffectKind::Lut(settings) => Some(VideoEffect::Lut {
            table: settings.table().clone(),
            input: settings.input(),
            strength: number(instance, "strength", at) / 100.0,
        }),
        EffectKind::Unknown(_) => None,
    }
}

/// Эффект звука в момент `at` от начала клипа. `None` — эффект изображения или неизвестный
/// этой версии.
pub(super) fn audio_effect(instance: &EffectInstance, at: Time) -> Option<AudioEffect> {
    let EffectKind::Catalog(settings) = instance.kind() else {
        return None;
    };
    let number = |key| number(instance, key, at);
    Some(match built_in(settings)? {
        BuiltInEffect::Equalizer => AudioEffect::Equalizer {
            low_db: number("low"),
            mid_db: number("mid"),
            high_db: number("high"),
        },
        BuiltInEffect::Compressor => AudioEffect::Compressor {
            threshold_db: number("threshold"),
            ratio: number("ratio"),
        },
        BuiltInEffect::NoiseReduction => AudioEffect::NoiseReduction {
            strength: number("strength") / 100.0,
        },
        BuiltInEffect::HighPass => AudioEffect::HighPass {
            frequency_hz: number("frequency"),
        },
        BuiltInEffect::LowPass => AudioEffect::LowPass {
            frequency_hz: number("frequency"),
        },
        BuiltInEffect::GaussianBlur
        | BuiltInEffect::Sharpen
        | BuiltInEffect::Denoise
        | BuiltInEffect::ChromaKey
        | BuiltInEffect::Vignette
        | BuiltInEffect::FlipHorizontal
        | BuiltInEffect::FlipVertical
        | BuiltInEffect::ColorAdjust
        | BuiltInEffect::Tint
        | BuiltInEffect::Monochrome => return None,
    })
}

pub(super) const fn transition(kind: BuiltInTransition) -> TransitionKind {
    match kind {
        BuiltInTransition::CrossDissolve => TransitionKind::CrossDissolve,
        BuiltInTransition::FadeThroughBlack => TransitionKind::FadeThroughBlack,
        BuiltInTransition::FadeThroughWhite => TransitionKind::FadeThroughWhite,
        BuiltInTransition::WipeLeft => TransitionKind::WipeLeft,
        BuiltInTransition::WipeRight => TransitionKind::WipeRight,
        BuiltInTransition::SlideLeft => TransitionKind::SlideLeft,
        BuiltInTransition::SlideRight => TransitionKind::SlideRight,
        BuiltInTransition::PushUp => TransitionKind::PushUp,
        BuiltInTransition::CircleOpen => TransitionKind::CircleOpen,
        BuiltInTransition::ZoomIn => TransitionKind::ZoomIn,
        BuiltInTransition::Blur => TransitionKind::Blur,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ids::EffectId;

    #[test]
    fn every_effect_has_exactly_one_engine_side() {
        for effect in BuiltInEffect::ALL {
            let kind = EffectKind::from(effect);
            let instance = EffectInstance::new(EffectId::from_value(1), kind);
            assert_ne!(
                video_effect(&instance, Time::ZERO, &EffectPermits::default()).is_some(),
                audio_effect(&instance, Time::ZERO).is_some(),
                "{effect:?}"
            );
        }
    }
}
