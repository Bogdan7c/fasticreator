//! Ключевые кадры в файле проекта.
//!
//! Анимация пишется списком «ручка — ключи», одинаково для вида клипа и для эффекта. Прежние
//! версии хранили шесть дорожек с одной плавностью на дорожку: они читаются и переводятся в
//! нынешние ключи так, чтобы картинка не изменилась.
use super::{
    error::LoadError,
    knobs::{KnobValueFile, knob_id_of, knob_value_file, knob_value_of},
};
use crate::model::{
    clip_style::ClipStyle,
    creative::EffectKeyframes,
    keyframe::{
        ClipKeyframes, Curve, CurveHandle, Easing, EasingPreset, Keyframe, KeyframeError,
        KeyframeTrack, ParameterTracks, StyleParameter,
    },
    mask::{MaskKeyframes, MaskParameter, MaskShape},
    text::{TextKeyframes, TextParameter},
    time::Time,
};
use effect_catalog::{Id, KnobValue};
use serde::{Deserialize, Serialize};

/// Ключи одной ручки.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimatedParameterFile<V = f32> {
    pub parameter: String,
    pub keys: Vec<KeyFile<V>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KeyFile<V = f32> {
    pub at_ticks: i64,
    pub value: V,
    /// Ход к следующему ключу; у ровного хода записи нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easing: Option<EasingFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EasingFile {
    /// Значение стоит до следующего ключа.
    Hold,
    /// Две точки кривой, у каждой доля времени и доля пути.
    Curve([[f32; 2]; 2]),
}

/// Имя свойства в файле. Менять нельзя: старые проекты потеряют анимацию.
const fn style_key(parameter: StyleParameter) -> &'static str {
    match parameter {
        StyleParameter::PositionX => "position_x",
        StyleParameter::PositionY => "position_y",
        StyleParameter::Scale => "scale",
        StyleParameter::ScaleY => "scale_y",
        StyleParameter::Rotation => "rotation",
        StyleParameter::Opacity => "opacity",
        StyleParameter::CropLeft => "crop_left",
        StyleParameter::CropRight => "crop_right",
        StyleParameter::CropTop => "crop_top",
        StyleParameter::CropBottom => "crop_bottom",
        StyleParameter::Exposure => "exposure",
        StyleParameter::Saturation => "saturation",
        StyleParameter::Volume => "volume",
    }
}

pub(super) fn style_animation_file(keyframes: &ClipKeyframes) -> Vec<AnimatedParameterFile> {
    animation_file(keyframes, style_key)
}

/// Ключи всех ручек эффекта, в том числе тех, которых в нынешней его версии нет.
pub(super) fn effect_animation_file(
    keyframes: &EffectKeyframes,
) -> Vec<AnimatedParameterFile<KnobValueFile>> {
    let file = |(key, track): (Id, &KeyframeTrack<KnobValue>)| AnimatedParameterFile {
        parameter: key.as_str().to_owned(),
        keys: track
            .keys()
            .iter()
            .map(|key| KeyFile {
                at_ticks: key.at.ticks(),
                value: knob_value_file(&key.value),
                easing: easing_file(key.easing),
            })
            .collect(),
    };
    keyframes.iter().map(file).collect()
}

pub(super) fn mask_animation_file(keyframes: &MaskKeyframes) -> Vec<AnimatedParameterFile> {
    animation_file(keyframes, MaskParameter::key)
}

pub(super) fn text_animation_file(keyframes: &TextKeyframes) -> Vec<AnimatedParameterFile> {
    animation_file(keyframes, TextParameter::key)
}

fn animation_file<K: Ord + Copy>(
    tracks: &ParameterTracks<K>,
    name: impl Fn(K) -> &'static str,
) -> Vec<AnimatedParameterFile> {
    tracks
        .iter()
        .map(|(parameter, track)| AnimatedParameterFile {
            parameter: name(parameter).to_owned(),
            keys: track.keys().iter().map(key_file).collect(),
        })
        .collect()
}

fn key_file(key: &Keyframe) -> KeyFile {
    KeyFile {
        at_ticks: key.at.ticks(),
        value: key.value,
        easing: easing_file(key.easing),
    }
}

/// Ровный ход записи не имеет.
pub(super) fn easing_file(easing: Easing) -> Option<EasingFile> {
    let point = |handle: CurveHandle| [handle.time(), handle.value()];
    let file = match easing {
        Easing::Hold => EasingFile::Hold,
        Easing::Curve(curve) => EasingFile::Curve([point(curve.start), point(curve.finish)]),
    };
    (easing != Easing::default()).then_some(file)
}

pub(super) fn style_animation_of(
    file: &[AnimatedParameterFile],
) -> Result<ClipKeyframes, LoadError> {
    animation_of(file, |name| {
        let mut parameters = StyleParameter::ALL.into_iter();
        parameters.find(|parameter| style_key(*parameter) == name)
    })
}

/// Ключи ручек эффекта. Ручки, которой у эффекта нет, в списке тоже остаются: эффект или его
/// прежняя версия могут вернуться.
pub(super) fn effect_animation_of(
    file: &[AnimatedParameterFile<KnobValueFile>],
) -> Result<EffectKeyframes, LoadError> {
    let track = |animated: &AnimatedParameterFile<KnobValueFile>| {
        let key = |key: &KeyFile<KnobValueFile>| {
            Ok(Keyframe {
                at: Time::from_ticks(key.at_ticks),
                value: knob_value_of(&key.value)?,
                easing: easing_of(key.easing)?,
            })
        };
        let keys: Result<Vec<_>, LoadError> = animated.keys.iter().map(key).collect();
        let track = KeyframeTrack::from_keys(keys?).map_err(LoadError::Keyframe)?;
        Ok((knob_id_of(&animated.parameter)?, track))
    };
    let tracks: Result<Vec<_>, LoadError> = file.iter().map(track).collect();
    Ok(ParameterTracks::from_tracks(tracks?))
}

/// Анимация маски. Ручки, которой у этой фигуры нет, пропускаются.
pub(super) fn mask_animation_of(
    file: &[AnimatedParameterFile],
    shape: MaskShape,
) -> Result<MaskKeyframes, LoadError> {
    animation_of(file, |name| {
        MaskParameter::from_key(name).filter(|parameter| parameter.belongs_to(shape))
    })
}

pub(super) fn text_animation_of(
    file: &[AnimatedParameterFile],
) -> Result<TextKeyframes, LoadError> {
    animation_of(file, TextParameter::from_key)
}

fn animation_of<K: Ord + Copy>(
    file: &[AnimatedParameterFile],
    parameter: impl Fn(&str) -> Option<K>,
) -> Result<ParameterTracks<K>, LoadError> {
    let mut tracks = Vec::new();
    for animated in file {
        let Some(parameter) = parameter(&animated.parameter) else {
            continue;
        };
        let keys: Result<Vec<_>, _> = animated.keys.iter().map(key_of).collect();
        let track = KeyframeTrack::from_keys(keys?).map_err(LoadError::Keyframe)?;
        tracks.push((parameter, track));
    }
    Ok(ParameterTracks::from_tracks(tracks))
}

fn key_of(file: &KeyFile) -> Result<Keyframe, LoadError> {
    Ok(Keyframe {
        at: Time::from_ticks(file.at_ticks),
        value: file.value,
        easing: easing_of(file.easing)?,
    })
}

pub(super) fn easing_of(file: Option<EasingFile>) -> Result<Easing, LoadError> {
    let point = |[time, value]: [f32; 2]| {
        CurveHandle::new(time, value).ok_or(LoadError::Keyframe(KeyframeError::NotFiniteValue))
    };
    Ok(match file {
        None => Easing::default(),
        Some(EasingFile::Hold) => Easing::Hold,
        Some(EasingFile::Curve([start, finish])) => Easing::Curve(Curve {
            start: point(start)?,
            finish: point(finish)?,
        }),
    })
}

/// Шесть дорожек прежних версий. Только читаются.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LegacyKeyframesFile {
    #[serde(default)]
    position_x: LegacyTrackFile,
    #[serde(default)]
    position_y: LegacyTrackFile,
    #[serde(default)]
    scale: LegacyTrackFile,
    #[serde(default)]
    rotation: LegacyTrackFile,
    #[serde(default)]
    opacity: LegacyTrackFile,
    #[serde(default)]
    volume: LegacyTrackFile,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct LegacyTrackFile {
    #[serde(default)]
    interpolation: LegacyInterpolationFile,
    #[serde(default)]
    keys: Vec<KeyFile>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum LegacyInterpolationFile {
    Hold,
    #[default]
    Linear,
}

pub(super) fn legacy_animation_of(
    file: &LegacyKeyframesFile,
    constant: &ClipStyle,
) -> Result<ClipKeyframes, LoadError> {
    let tracks = [
        (StyleParameter::PositionX, &file.position_x),
        (StyleParameter::PositionY, &file.position_y),
        (StyleParameter::Scale, &file.scale),
        (StyleParameter::Rotation, &file.rotation),
        (StyleParameter::Opacity, &file.opacity),
        (StyleParameter::Volume, &file.volume),
    ];
    let tracks: Result<Vec<_>, _> = tracks
        .into_iter()
        .map(|(parameter, track)| Ok((parameter, legacy_track(track, parameter.read(constant))?)))
        .collect();
    Ok(ParameterTracks::from_tracks(tracks?))
}

fn legacy_track(file: &LegacyTrackFile, constant: f32) -> Result<KeyframeTrack, LoadError> {
    let easing = match file.interpolation {
        LegacyInterpolationFile::Hold => Easing::Hold,
        LegacyInterpolationFile::Linear => EasingPreset::Linear.easing(),
    };
    let mut keys: Vec<_> = file
        .keys
        .iter()
        .map(|key| Keyframe {
            at: Time::from_ticks(key.at_ticks),
            value: key.value,
            easing,
        })
        .collect();
    // Раньше до первого ключа действовало постоянное значение, а к ключу оно менялось скачком.
    // Теперь там держится значение первого ключа, поэтому прежний скачок становится ключом.
    let first = keys.iter().min_by_key(|key| key.at.ticks()).copied();
    if first.is_some_and(|key| key.at > Time::ZERO && key.value != constant) {
        keys.push(Keyframe {
            at: Time::ZERO,
            value: constant,
            easing: Easing::Hold,
        });
    }
    KeyframeTrack::from_keys(keys).map_err(LoadError::Keyframe)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy(interpolation: &str) -> KeyframeTrack {
        let file = serde_json::json!({"opacity": {
            "interpolation": interpolation,
            "keys": [{"at_ticks": 100, "value": 20.0}, {"at_ticks": 200, "value": 60.0}],
        }});
        let file = serde_json::from_value(file).unwrap();
        let animation = legacy_animation_of(&file, &ClipStyle::default()).unwrap();
        animation.track(StyleParameter::Opacity).unwrap().clone()
    }

    #[test]
    fn animation_of_an_old_project_looks_the_same() {
        let shown = |track: &KeyframeTrack| {
            [0, 99, 100, 150, 200, 900].map(|at| track.evaluate(Time::from_ticks(at)).unwrap())
        };
        assert_eq!(
            shown(&legacy("linear")),
            [100.0, 100.0, 20.0, 40.0, 60.0, 60.0]
        );
        assert_eq!(
            shown(&legacy("hold")),
            [100.0, 100.0, 20.0, 20.0, 60.0, 60.0]
        );
    }

    #[test]
    fn every_property_has_its_own_name_in_the_file() {
        let names: std::collections::BTreeSet<_> =
            StyleParameter::ALL.into_iter().map(style_key).collect();
        assert_eq!(names.len(), StyleParameter::ALL.len());
    }

    #[test]
    fn a_broken_curve_is_refused() {
        let key = KeyFile {
            at_ticks: 0,
            value: 1.0,
            easing: Some(EasingFile::Curve([[f32::NAN, 0.0], [1.0, 1.0]])),
        };
        let file = [AnimatedParameterFile {
            parameter: "opacity".into(),
            keys: vec![key],
        }];
        assert!(style_animation_of(&file).is_err());
    }
}
