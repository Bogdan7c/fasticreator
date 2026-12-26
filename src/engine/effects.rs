//! Перевод эффектов и переходов документа в язык движка: проценты и градусы — в его единицы.

use super::{
    effect_past::past,
    effect_permits::EffectPermits,
    masks::Moment,
    plan::track::PlaybackClip,
    timeline::{Air, to_media_time},
};
use crate::model::{
    creative::{EffectInstance, EffectKind, RippleKnob, Ripples},
    effects::BuiltInEffect,
    ids::EffectId,
    simulation::frame_ratio,
    time::Time,
};
use effect_catalog::Settings;
use media_engine::{
    effect_cost::EffectCost,
    timeline::{AudioEffect, VideoEffect, WaveFlow, WaveLook, WaveSource, Waves},
};
use std::sync::Arc;

/// Что эффектам нужно знать о монтаже вокруг клипа. Копия дешёвая.
#[derive(Debug, Clone, Default)]
pub(super) struct Around {
    pub(super) permits: EffectPermits,
    /// Ветер и тяжесть: их чувствуют эффекты со своим расчётом.
    pub(super) air: Arc<Air>,
}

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

/// Картинку меняют проходы; звуковой эффект описан без них.
fn draws(settings: &Settings) -> bool {
    !settings.effect().passes().is_empty()
}

/// Эффект изображения в момент `at` от начала клипа. `None` — эффект звуковой или неизвестный
/// этой версии либо ещё не проверен; от момента это не зависит.
pub(super) fn video_effect(
    instance: &EffectInstance,
    at: &Moment<'_>,
    around: &Around,
) -> Option<VideoEffect> {
    match instance.kind() {
        EffectKind::Catalog(settings) => draws(settings).then(|| {
            let cost = around.permits.cost(settings.effect())?;
            let settings = instance.settings_at(at.local)?;
            Some(VideoEffect::Catalog {
                settings,
                cost,
                head_start: to_media_time(instance.head_start()),
                past: past(instance, at.clip, at.shown, &around.air),
            })
        })?,
        EffectKind::Lut(settings) => Some(VideoEffect::Lut {
            table: settings.table().clone(),
            input: settings.input(),
            strength: number(instance, "strength", at.local) / 100.0,
        }),
        EffectKind::Unknown(_) => None,
    }
}

/// На сколько точек проекта пологая волна сдвигает картинку в кадре обычной высоты, в пересчёте на склон в единицу.
const BENDS: f32 = 150.0;

/// Вода одного эффекта в один момент: ждать её будет тот, кто рисует.
#[derive(Debug)]
struct Water {
    clip: PlaybackClip,
    effect: EffectId,
    shown: Time,
}

impl WaveSource for Water {
    fn flow(&self) -> Option<WaveFlow> {
        self.clip.waves_at(self.effect, self.shown)
    }
}

/// Рябь: где её вода и как она выглядит.
pub(super) fn ripples(effect: EffectId, own: &Ripples<'_>, at: &Moment<'_>) -> VideoEffect {
    let share = |knob| own.number(knob, at.local) / 100.0;
    VideoEffect::Ripples {
        waves: Waves(Arc::new(Water {
            clip: at.clip.clone(),
            effect,
            shown: at.shown,
        })),
        look: WaveLook {
            bends: BENDS * share(RippleKnob::Strength) * frame_ratio(at.clip.project_frame()),
            shine: share(RippleKnob::Shine),
            mix: f64::from(share(RippleKnob::Mix)),
        },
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
        | BuiltInEffect::Correction
        | BuiltInEffect::Tint
        | BuiltInEffect::Monochrome => return None,
    })
}

/// Настройки перехода и его цена. `None`: такого эффекта здесь нет или он ещё не проверен.
pub(super) fn transition(
    kind: &EffectKind,
    permits: &EffectPermits,
) -> Option<(Settings, EffectCost)> {
    match kind {
        EffectKind::Catalog(settings) => {
            let cost = permits.cost(settings.effect())?;
            Some((settings.clone(), cost))
        }
        EffectKind::Lut(_) | EffectKind::Unknown(_) => None,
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
                draws(instance.kind().settings().unwrap()),
                audio_effect(&instance, Time::ZERO).is_some(),
                "{effect:?}"
            );
        }
    }
}
