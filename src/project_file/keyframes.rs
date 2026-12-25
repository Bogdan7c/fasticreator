//! Ключевые кадры в файле проекта.
//!
//! Анимация пишется списком «ручка — ключи», одинаково для вида клипа и для эффекта. Прежние
//! версии хранили шесть дорожек с одной плавностью на дорожку: они читаются и переводятся в
//! нынешние ключи так, чтобы картинка не изменилась.
use super::{
    error::LoadError,
    knobs::{KnobValueFile, knob_id_of, knob_value_file, knob_value_of},
    leads::{LeadFile, lead_file, lead_of},
};
use crate::model::{
    clip_style::ClipStyle,
    keyframe::{
        Bend, ClipKeyframes, Curve, CurveHandle, Easing, EasingPreset, KeyValue, Keyframe,
        KeyframeError, KeyframeTrack, KnobKeyframes, MotionPath, ParameterTracks, PathPoint,
        Repeat, RepeatWay, Spring, StyleParameter, Whisker,
    },
    lead::Lead,
    mask::{MaskKeyframes, MaskParameter, MaskShape, MaskVector},
    text::{TextKeyframes, TextParameter},
    time::Time,
};
use property::{Id, KnobValue};
use serde::{Deserialize, Serialize};

/// Ключи одной ручки.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimatedParameterFile<V = f32> {
    pub parameter: String,
    pub keys: Vec<KeyFile<V>>,
    /// Без записи после последнего ключа значение стоит.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<RepeatFile>,
    /// Кто ведёт ручку. Ключей у такой ручки может и не быть.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LeadFile>,
}

/// Повтор ключей после последнего.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RepeatFile {
    pub way: RepeatWayFile,
    /// Ключи раньше этого времени играются один раз.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub from_ticks: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatWayFile {
    Again,
    BackAndForth,
}

const fn is_zero(ticks: &i64) -> bool {
    *ticks == 0
}

pub(super) fn repeat_file(repeat: Option<Repeat>) -> Option<RepeatFile> {
    repeat.map(|repeat| RepeatFile {
        way: match repeat.way {
            RepeatWay::Again => RepeatWayFile::Again,
            RepeatWay::BackAndForth => RepeatWayFile::BackAndForth,
        },
        from_ticks: repeat.from.ticks(),
    })
}

/// Собирает дорожку вместе с повтором.
fn track_of<V: KeyValue>(
    keys: Vec<Keyframe<V>>,
    repeat: Option<RepeatFile>,
) -> Result<KeyframeTrack<V>, LoadError> {
    let mut track = KeyframeTrack::from_keys(keys).map_err(LoadError::Keyframe)?;
    track.set_repeat(repeat.map(|repeat| Repeat {
        way: match repeat.way {
            RepeatWayFile::Again => RepeatWay::Again,
            RepeatWayFile::BackAndForth => RepeatWay::BackAndForth,
        },
        from: Time::from_ticks(repeat.from_ticks),
    }));
    Ok(track)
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
    /// Пружина: отскок и часть хода, которая досталась отрезку.
    Spring { bounce: f32, part: [f32; 2] },
}

pub(super) fn style_animation_file(keyframes: &ClipKeyframes) -> Vec<AnimatedParameterFile> {
    let key = |parameter: StyleParameter| parameter.described().key();
    let list = animation_file(keyframes.iter(), key);
    with_leads(list, keyframes.leads(), key)
}

/// Добавляет в список связи. Ручка без ключей получает строку только со связью.
fn with_leads<'a, K: Copy, V>(
    mut list: Vec<AnimatedParameterFile<V>>,
    leads: impl Iterator<Item = (K, &'a Lead)>,
    key: impl Fn(K) -> &'static str,
) -> Vec<AnimatedParameterFile<V>> {
    for (parameter, lead) in leads {
        let (name, link) = (key(parameter), Some(lead_file(lead)));
        match list.iter_mut().find(|known| known.parameter == name) {
            Some(known) => known.link = link,
            None => list.push(AnimatedParameterFile {
                parameter: name.to_owned(),
                keys: Vec::new(),
                repeat: None,
                link,
            }),
        }
    }
    list
}

pub(super) fn knob_keys_file(track: &KeyframeTrack<KnobValue>) -> Vec<KeyFile<KnobValueFile>> {
    let keys = track.keys().iter().map(|key| KeyFile {
        at_ticks: key.at.ticks(),
        value: knob_value_file(&key.value),
        easing: easing_file(key.easing),
    });
    keys.collect()
}

pub(super) fn knob_track_of(
    keys: &[KeyFile<KnobValueFile>],
    repeat: Option<RepeatFile>,
) -> Result<KeyframeTrack<KnobValue>, LoadError> {
    let key = |key: &KeyFile<KnobValueFile>| {
        Ok(Keyframe {
            at: Time::from_ticks(key.at_ticks),
            value: knob_value_of(&key.value)?,
            easing: easing_of(key.easing)?,
        })
    };
    let keys: Result<Vec<_>, LoadError> = keys.iter().map(key).collect();
    track_of(keys?, repeat)
}

/// Ключи всех ручек эффекта или фигуры, в том числе тех, которых в нынешней их версии нет.
pub(super) fn knob_animation_file(
    keyframes: &KnobKeyframes,
) -> Vec<AnimatedParameterFile<KnobValueFile>> {
    let file = |(key, track): (Id, &KeyframeTrack<KnobValue>)| AnimatedParameterFile {
        parameter: key.as_str().to_owned(),
        keys: knob_keys_file(track),
        repeat: repeat_file(track.repeat()),
        link: None,
    };
    let list = keyframes.iter().map(file).collect();
    with_leads(list, keyframes.leads(), Id::as_str)
}

pub(super) fn mask_animation_file(keyframes: &MaskKeyframes) -> Vec<AnimatedParameterFile> {
    let list = animation_file(keyframes.iter(), MaskParameter::key);
    with_leads(list, keyframes.leads(), MaskParameter::key)
}

pub(super) fn text_animation_file(keyframes: &TextKeyframes) -> Vec<AnimatedParameterFile> {
    let list = animation_file(keyframes.iter(), TextParameter::key);
    with_leads(list, keyframes.leads(), TextParameter::key)
}

fn animation_file<'a, K: Copy>(
    tracks: impl Iterator<Item = (K, &'a KeyframeTrack)>,
    name: impl Fn(K) -> &'static str,
) -> Vec<AnimatedParameterFile> {
    tracks
        .map(|(parameter, track)| AnimatedParameterFile {
            parameter: name(parameter).to_owned(),
            keys: track.keys().iter().map(key_file).collect(),
            repeat: repeat_file(track.repeat()),
            link: None,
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
pub(crate) fn easing_file(easing: Easing) -> Option<EasingFile> {
    let point = |handle: CurveHandle| [handle.time(), handle.value()];
    let file = match easing {
        Easing::Hold => EasingFile::Hold,
        Easing::Curve(curve) => EasingFile::Curve([point(curve.start), point(curve.finish)]),
        Easing::Spring(spring) => EasingFile::Spring {
            bounce: spring.bounce(),
            part: spring.part().into(),
        },
    };
    (easing != Easing::default()).then_some(file)
}

/// Ключ пути: место и то, как через него идёт линия.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PathKeyFile {
    pub at_ticks: i64,
    pub place: [f32; 2],
    #[serde(default, skip_serializing_if = "is_smooth")]
    pub bend: BendFile,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easing: Option<EasingFile>,
}

/// Усы пишутся, только когда их поставила рука: плавная точка находит их сама.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BendFile {
    #[default]
    Smooth,
    Corner,
    Free {
        arriving: [f32; 2],
        leaving: [f32; 2],
    },
}

fn is_smooth(bend: &BendFile) -> bool {
    *bend == BendFile::Smooth
}

pub(super) fn path_file(path: &MotionPath) -> Vec<PathKeyFile> {
    path_keys_file(path.track())
}

pub(super) fn path_keys_file(track: &KeyframeTrack<PathPoint>) -> Vec<PathKeyFile> {
    let pair = |vector: MaskVector| [vector.x, vector.y];
    let keys = track.keys().iter();
    keys.map(|key| PathKeyFile {
        at_ticks: key.at.ticks(),
        place: pair(key.value.place()),
        bend: match key.value.bend() {
            Bend::Smooth => BendFile::Smooth,
            Bend::Corner => BendFile::Corner,
            Bend::Free => BendFile::Free {
                arriving: pair(key.value.whisker(Whisker::Arriving)),
                leaving: pair(key.value.whisker(Whisker::Leaving)),
            },
        },
        easing: easing_file(key.easing),
    })
    .collect()
}

fn path_of(file: &[PathKeyFile], repeat: Option<RepeatFile>) -> Result<MotionPath, LoadError> {
    path_track_of(file, repeat).map(MotionPath::new)
}

pub(super) fn path_track_of(
    file: &[PathKeyFile],
    repeat: Option<RepeatFile>,
) -> Result<KeyframeTrack<PathPoint>, LoadError> {
    let vector = |[x, y]: [f32; 2]| MaskVector::new(x, y);
    let key = |key: &PathKeyFile| {
        let place = vector(key.place);
        Ok(Keyframe {
            at: Time::from_ticks(key.at_ticks),
            value: match key.bend {
                BendFile::Smooth => PathPoint::new(place, Bend::Smooth),
                BendFile::Corner => PathPoint::new(place, Bend::Corner),
                BendFile::Free { arriving, leaving } => {
                    PathPoint::free(place, vector(arriving), vector(leaving))
                }
            },
            easing: easing_of(key.easing)?,
        })
    };
    let keys: Result<Vec<_>, LoadError> = file.iter().map(key).collect();
    track_of(keys?, repeat)
}

/// Ключи вида клипа. Путь вместе с ключами одной оси бывает только в испорченном файле: тогда
/// действует путь.
pub(super) fn style_animation_of(
    numbers: &[AnimatedParameterFile],
    path: &[PathKeyFile],
    path_repeat: Option<RepeatFile>,
    path_link: Option<&LeadFile>,
) -> Result<ClipKeyframes, LoadError> {
    let path = path_of(path, path_repeat)?;
    let mut numbers = animation_of(numbers, |name| {
        let mut parameters = StyleParameter::ALL.into_iter();
        parameters.find(|parameter| parameter.described().key() == name)
    })?;
    let place_lead = path_link.map(lead_of).transpose()?;
    if path.is_animated() || place_lead.is_some() {
        numbers.retain(|parameter: StyleParameter| !StyleParameter::PLACE.contains(&parameter));
    }
    Ok(ClipKeyframes::new(numbers, path).with_place_lead(place_lead))
}

/// Ключи ручек эффекта или фигуры. Ручки, которой у них нет, в списке тоже остаются: прежняя
/// версия эффекта или прежний вид фигуры могут вернуться.
pub(super) fn knob_animation_of(
    file: &[AnimatedParameterFile<KnobValueFile>],
) -> Result<KnobKeyframes, LoadError> {
    let track = |animated: &AnimatedParameterFile<KnobValueFile>| {
        let track = knob_track_of(&animated.keys, animated.repeat)?;
        Ok((knob_id_of(&animated.parameter)?, track))
    };
    let tracks: Result<Vec<_>, LoadError> = file.iter().map(track).collect();
    let mut known = ParameterTracks::from_tracks(tracks?);
    for animated in file {
        if let Some(link) = &animated.link {
            known.set_lead(knob_id_of(&animated.parameter)?, Some(lead_of(link)?));
        }
    }
    Ok(known)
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
    let mut leads = Vec::new();
    for animated in file {
        let Some(parameter) = parameter(&animated.parameter) else {
            continue;
        };
        let keys: Result<Vec<_>, _> = animated.keys.iter().map(key_of).collect();
        let track = track_of(keys?, animated.repeat)?;
        tracks.push((parameter, track));
        if let Some(link) = &animated.link {
            leads.push((parameter, lead_of(link)?));
        }
    }
    let mut known = ParameterTracks::from_tracks(tracks);
    for (parameter, lead) in leads {
        known.set_lead(parameter, Some(lead));
    }
    Ok(known)
}

fn key_of(file: &KeyFile) -> Result<Keyframe, LoadError> {
    Ok(Keyframe {
        at: Time::from_ticks(file.at_ticks),
        value: file.value,
        easing: easing_of(file.easing)?,
    })
}

pub(crate) fn easing_of(file: Option<EasingFile>) -> Result<Easing, LoadError> {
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
        Some(EasingFile::Spring { bounce, part }) => {
            let spring = Spring::piece(bounce, part[0], part[1]);
            Easing::Spring(spring.ok_or(LoadError::Keyframe(KeyframeError::NotFiniteValue))?)
        }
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
    let numbers = ParameterTracks::from_tracks(tracks?);
    Ok(ClipKeyframes::new(numbers, MotionPath::default()))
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
    use crate::model::keyframe::settled;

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
            let knob = StyleParameter::Opacity.described().knob();
            [0, 99, 100, 150, 200, 900]
                .map(|at| settled(knob, &0.0, Some(track), None, Time::from_ticks(at)))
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
        let names: std::collections::BTreeSet<_> = StyleParameter::ALL
            .map(|it| it.described().key())
            .into_iter()
            .collect();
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
            repeat: None,
            link: None,
            parameter: "opacity".into(),
            keys: vec![key],
        }];
        assert!(style_animation_of(&file, &[], None, None).is_err());
    }
}
