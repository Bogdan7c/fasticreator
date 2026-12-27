//! Точки скорости клипа в файле проекта.
use super::{
    error::LoadError,
    keyframes::{EasingFile, easing_file, easing_of},
    read::rational_of,
    schema::RationalFile,
    write::rational_file,
};
use crate::model::{
    project::Speed,
    speed_curve::{FrameFill, SoundPitch, SpeedCurve, SpeedPoint, SpeedRamp, SpeedRendering},
    time::Time,
};
use serde::{Deserialize, Serialize};

/// Точка, с которой начинается участок со своей скоростью. Всё время — время материала.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpeedPointFile {
    pub at_ticks: i64,
    pub speed: RationalFile,
    pub ramp_before_ticks: i64,
    pub ramp_after_ticks: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easing: Option<EasingFile>,
}

/// Обычные ответы не пишутся вовсе.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedRenderingFile {
    pub pitch_follows_speed: bool,
    #[serde(skip_serializing_if = "FrameFillFile::is_usual")]
    pub frames: FrameFillFile,
}

/// Чем заняты моменты, на которые у файла нет кадра.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameFillFile {
    #[default]
    Repeat,
    Blend,
    Smooth,
}

impl FrameFillFile {
    // Подпись задаёт serde: значение приходит ссылкой.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn is_usual(&self) -> bool {
        *self == Self::Repeat
    }
}

impl From<SpeedRendering> for SpeedRenderingFile {
    fn from(rendering: SpeedRendering) -> Self {
        Self {
            pitch_follows_speed: rendering.pitch == SoundPitch::FollowSpeed,
            frames: match rendering.frames {
                FrameFill::Repeat => FrameFillFile::Repeat,
                FrameFill::Blend => FrameFillFile::Blend,
                FrameFill::Smooth => FrameFillFile::Smooth,
            },
        }
    }
}

impl From<SpeedRenderingFile> for SpeedRendering {
    fn from(file: SpeedRenderingFile) -> Self {
        Self {
            pitch: if file.pitch_follows_speed {
                SoundPitch::FollowSpeed
            } else {
                SoundPitch::Keep
            },
            frames: match file.frames {
                FrameFillFile::Repeat => FrameFill::Repeat,
                FrameFillFile::Blend => FrameFill::Blend,
                FrameFillFile::Smooth => FrameFill::Smooth,
            },
        }
    }
}

pub(super) fn speed_points_file(curve: &SpeedCurve) -> Vec<SpeedPointFile> {
    let point = |point: &SpeedPoint| SpeedPointFile {
        at_ticks: point.at.ticks(),
        speed: rational_file(point.speed.ratio()),
        ramp_before_ticks: point.ramp.before.ticks(),
        ramp_after_ticks: point.ramp.after.ticks(),
        easing: easing_file(point.ramp.easing),
    };
    curve.points().iter().map(point).collect()
}

pub(super) fn speed_curve_of(
    first: RationalFile,
    points: &[SpeedPointFile],
) -> Result<SpeedCurve, LoadError> {
    let speed = |file| Speed::from_ratio(rational_of(file)?).map_err(LoadError::Value);
    let points = points.iter().map(|point| {
        Ok(SpeedPoint {
            at: Time::from_ticks(point.at_ticks),
            speed: speed(point.speed)?,
            ramp: SpeedRamp {
                before: Time::from_ticks(point.ramp_before_ticks),
                after: Time::from_ticks(point.ramp_after_ticks),
                easing: easing_of(point.easing)?,
            },
        })
    });
    let points = points.collect::<Result<Vec<_>, LoadError>>()?;
    SpeedCurve::new(speed(first)?, points).map_err(LoadError::Value)
}
