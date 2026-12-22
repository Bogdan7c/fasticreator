//! Громкость клипа целиком: одно число или ход по ключам.
use super::{Clip, ClipOpError, EditOutcome, Project};
use crate::model::ids::ClipId;
use crate::model::keyframe::{KeyframeError, KeyframeParameter, KeyframeTrack, StyleParameter};
use crate::model::sound_mix::Volume;
use crate::model::time::Time;

/// Линия громкости одного клипа. Время — от его левого края.
#[derive(Debug, Clone, PartialEq)]
pub enum VolumeLine {
    Level(Volume),
    /// Ключи хранят проценты размаха, как и весь вид клипа. Пустой дорожка не бывает.
    Keys(KeyframeTrack),
}

impl VolumeLine {
    pub fn keys(&self) -> &[crate::model::keyframe::Keyframe] {
        match self {
            Self::Level(_) => &[],
            Self::Keys(track) => track.keys(),
        }
    }

    pub fn at(&self, local: Time) -> Volume {
        match self {
            Self::Level(volume) => *volume,
            Self::Keys(track) => track
                .evaluate(local)
                .map_or(Volume::UNITY, Volume::from_percent),
        }
    }
}

impl Clip {
    pub fn volume_line(&self) -> VolumeLine {
        match self.keyframe_track(KeyframeParameter::Style(StyleParameter::Volume)) {
            Some(track) => VolumeLine::Keys(track.clone()),
            None => VolumeLine::Level(Volume::from_percent(self.style.volume)),
        }
    }

    /// Во сколько раз клип меняет размах волны в этот момент: ключи вместе с нарастанием
    /// и затуханием. Ровно это слышно, и ровно это показывает форма волны.
    pub fn loudness_at(&self, local: Time) -> f32 {
        let volume = StyleParameter::Volume;
        let percent = self
            .keyframe_track(KeyframeParameter::Style(volume))
            .and_then(|track| track.evaluate(local))
            .unwrap_or(self.style.volume);
        (percent / 100.0).max(0.0) * self.fades().level_at(local, self.duration())
    }
}

impl Project {
    /// Заменяет громкость клипа целиком, вместе с ключами.
    pub fn set_clip_volume_line(
        &mut self,
        clip: ClipId,
        line: VolumeLine,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        let mut changed = clip.clone();
        match line {
            VolumeLine::Level(volume) => {
                changed.style.volume = volume.percent();
                let volume = StyleParameter::Volume;
                changed.keyframes.replace(volume, KeyframeTrack::default());
            }
            VolumeLine::Keys(track) => {
                if !track.is_animated() {
                    return Err(ClipOpError::Keyframe(KeyframeError::KeyNotFound));
                }
                changed.keyframes.replace(StyleParameter::Volume, track);
                changed
                    .keyframes
                    .validate_duration(changed.duration())
                    .map_err(ClipOpError::Keyframe)?;
            }
        }
        if changed == *clip {
            return Ok(EditOutcome::Unchanged);
        }
        *clip = changed;
        Ok(EditOutcome::Changed)
    }
}
