//! Громкость клипа целиком: одно число или ход по ключам.
use super::{Clip, ClipOpError, EditOutcome, Project};
use crate::model::ids::ClipId;
use crate::model::keyframe::settled;
use crate::model::keyframe::{KeyframeError, KeyframeTrack, StyleParameter};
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
        match self.keyframes.track(StyleParameter::Volume) {
            Some(track) => VolumeLine::Keys(track.clone()),
            None => VolumeLine::Level(Volume::from_percent(self.style.volume)),
        }
    }

    /// Во сколько раз клип меняет размах волны в этот момент: ключи вместе с нарастанием
    /// и затуханием. Ровно это слышно, и ровно это показывает форма волны.
    pub fn loudness_at(&self, local: Time) -> f32 {
        let volume = StyleParameter::Volume;
        let track = self.keyframes.track(volume);
        let percent = settled(
            volume.described().knob(),
            &self.style.volume,
            track,
            None,
            local,
        );
        percent / 100.0 * self.fades().level_at(local, self.duration())
    }
}

impl Clip {
    /// Громкость в долях самой громкой точки линии. Убавленная песня двигает титр так же, как
    /// громкая, а нарастание и затухание движение повторяет.
    pub(super) fn relative_loudness_at(&self, local: Time) -> f32 {
        let track = self.keyframes.track(StyleParameter::Volume);
        let loudest = track.map_or(self.style.volume, |track| {
            let keys = track.keys().iter().map(|key| key.value);
            keys.fold(0.0, f32::max)
        });
        if loudest <= 0.0 {
            return self.fades().level_at(local, self.duration());
        }
        self.loudness_at(local) * 100.0 / loudest
    }
}

impl Project {
    /// Заменяет громкость клипа целиком, вместе с ключами.
    pub(crate) fn set_clip_volume_line(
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
                changed
                    .keyframes
                    .numbers_mut()
                    .replace(volume, KeyframeTrack::default());
            }
            VolumeLine::Keys(track) => {
                if !track.is_animated() {
                    return Err(ClipOpError::Keyframe(KeyframeError::KeyNotFound));
                }
                changed
                    .keyframes
                    .numbers_mut()
                    .replace(StyleParameter::Volume, track);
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
