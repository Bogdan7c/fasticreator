//! Перевод эффектов и переходов документа в язык движка: проценты и градусы — в его единицы.

use crate::model::{
    creative::{EffectInstance, EffectKind},
    effects::{BuiltInEffect, BuiltInTransition},
    time::Time,
};
use effect_catalog::Settings;
use media_engine::timeline::{AudioEffect, ColorAdjust, Rgba, TransitionKind, VideoEffect};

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
/// этой версии; от момента это не зависит.
pub(super) fn video_effect(instance: &EffectInstance, at: Time) -> Option<VideoEffect> {
    let effect = match instance.kind() {
        EffectKind::Catalog(settings) => built_in(settings)?,
        EffectKind::Lut(settings) => {
            return Some(VideoEffect::Lut {
                table: settings.table().clone(),
                input: settings.input(),
                strength: number(instance, "strength", at) / 100.0,
            });
        }
        EffectKind::Unknown(_) => return None,
    };
    let number = |key| number(instance, key, at);
    let share = |key| number(key) / 100.0;
    Some(match effect {
        BuiltInEffect::GaussianBlur => VideoEffect::GaussianBlur {
            radius: number("radius"),
        },
        BuiltInEffect::Sharpen => VideoEffect::Sharpen {
            amount: share("strength"),
        },
        BuiltInEffect::Denoise => VideoEffect::Denoise {
            strength: share("strength"),
        },
        BuiltInEffect::ChromaKey => VideoEffect::ChromaKey {
            color: pure_hue(number("hue")),
            similarity: share("similarity"),
            softness: share("softness"),
        },
        BuiltInEffect::Vignette => VideoEffect::Vignette {
            strength: share("strength"),
        },
        BuiltInEffect::FlipHorizontal => VideoEffect::FlipHorizontal,
        BuiltInEffect::FlipVertical => VideoEffect::FlipVertical,
        BuiltInEffect::ColorAdjust => VideoEffect::ColorAdjust(ColorAdjust {
            contrast: share("contrast"),
            highlights: share("highlights"),
            shadows: share("shadows"),
            temperature: share("temperature"),
            tint: share("tint"),
        }),
        BuiltInEffect::Tint => VideoEffect::Tint {
            strength: share("strength"),
        },
        BuiltInEffect::Monochrome => VideoEffect::Monochrome,
        BuiltInEffect::Equalizer
        | BuiltInEffect::Compressor
        | BuiltInEffect::NoiseReduction
        | BuiltInEffect::HighPass
        | BuiltInEffect::LowPass => return None,
    })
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

/// Чистый цвет с заданным оттенком в градусах: так задаётся фон, который вырезает ключ.
fn pure_hue(degrees: f64) -> Rgba {
    let channel = |shift: f64| {
        // Расстояние по кругу до «своего» цвета канала: до 60° — полный, после 120° — ноль.
        let distance = ((degrees - shift).rem_euclid(360.0) - 180.0).abs();
        let away = 180.0 - distance;
        ((2.0 - away / 60.0).clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Rgba {
        red: channel(0.0),
        green: channel(120.0),
        blue: channel(240.0),
        alpha: u8::MAX,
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
                video_effect(&instance, Time::ZERO).is_some(),
                audio_effect(&instance, Time::ZERO).is_some(),
                "{effect:?}"
            );
        }
    }

    #[test]
    fn key_hue_becomes_a_pure_colour() {
        let rgb = |degrees| {
            let color = pure_hue(degrees);
            [color.red, color.green, color.blue]
        };
        assert_eq!(rgb(0.0), [255, 0, 0]);
        assert_eq!(rgb(60.0), [255, 255, 0]);
        assert_eq!(rgb(120.0), [0, 255, 0]);
        assert_eq!(rgb(180.0), [0, 255, 255]);
        assert_eq!(rgb(240.0), [0, 0, 255]);
        assert_eq!(rgb(300.0), [255, 0, 255]);
    }
}
