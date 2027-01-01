//! Присутствие клипа в готовом монтаже: выключатель и плавные нарастание с затуханием.

use super::{Clip, ClipOpError, EditOutcome, LinkPolicy, Project};
use crate::model::ids::ClipId;
use crate::model::inherit::inherits;
use crate::model::sound_care::VoiceCare;
use crate::model::time::Time;

/// Длина плавного нарастания и затухания звука. У картинки то же делают движения Fade.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClipFades {
    fade_in: Time,
    fade_out: Time,
}

essence::essence! {
    struct ClipFades { fade_in, fade_out }
}

inherits!(ClipFades { fade_in, fade_out; });

impl ClipFades {
    /// Отрицательная длина смысла не имеет и становится нулевой.
    pub fn new(fade_in: Time, fade_out: Time) -> Self {
        Self {
            fade_in: fade_in.max(Time::ZERO),
            fade_out: fade_out.max(Time::ZERO),
        }
    }

    pub const fn fade_in(self) -> Time {
        self.fade_in
    }

    pub const fn fade_out(self) -> Time {
        self.fade_out
    }

    /// Нарастания, которые помещаются в клип: каждое не длиннее того, что оставило другое.
    fn fitted(self, duration: Time) -> Self {
        let fade_in = self.fade_in.min(duration);
        let rest = Time::from_ticks(duration.ticks() - fade_in.ticks());
        Self {
            fade_in,
            fade_out: self.fade_out.min(rest),
        }
    }

    /// Доля присутствия от 0 до 1 в момент `inside` от начала клипа длиной `duration`.
    pub fn level_at(self, inside: Time, duration: Time) -> f32 {
        let share = |passed: i64, length: Time| {
            if length <= Time::ZERO {
                1.0
            } else {
                (passed as f64 / length.ticks() as f64).clamp(0.0, 1.0)
            }
        };
        let left = duration.ticks() - inside.ticks();
        (share(inside.ticks(), self.fade_in) * share(left, self.fade_out)) as f32
    }
}

impl Clip {
    /// Выключенный клип остаётся на дорожке, но не виден и не слышен.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn fades(&self) -> ClipFades {
        self.fades.fitted(self.duration())
    }

    /// Нарастания, какими их просили. Клип могли и укоротить: они вернутся, когда его снова растянут, поэтому в файл идут
    /// они, а не то, что помещается сейчас.
    pub fn asked_fades(&self) -> ClipFades {
        self.fades
    }
}

impl Project {
    pub(crate) fn set_clips_enabled(
        &mut self,
        clips: &[ClipId],
        enabled: bool,
        links: LinkPolicy,
    ) -> Result<EditOutcome, ClipOpError> {
        let mut outcome = EditOutcome::Unchanged;
        for id in self.with_partners(clips, links) {
            let clip = self.editable_clip_mut(id)?;
            if clip.enabled != enabled {
                clip.enabled = enabled;
                outcome = EditOutcome::Changed;
            }
        }
        Ok(outcome)
    }

    pub(crate) fn set_clip_fades(
        &mut self,
        clip: ClipId,
        fades: ClipFades,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        if clip.motion_subject().is_some() {
            return Err(ClipOpError::MotionRejected);
        }
        let fades = fades.fitted(clip.duration());
        if clip.fades == fades {
            return Ok(EditOutcome::Unchanged);
        }
        clip.fades = fades;
        Ok(EditOutcome::Changed)
    }

    /// Голос есть только у звука из файла: титрам и составным клипам ровнять нечего.
    pub(crate) fn set_clip_voice_care(
        &mut self,
        clip: ClipId,
        care: VoiceCare,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        if !clip.has_own_voice() {
            return Err(ClipOpError::TrackKindMismatch);
        }
        if clip.voice_care == care {
            return Ok(EditOutcome::Unchanged);
        }
        clip.voice_care = care;
        Ok(EditOutcome::Changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    #[test]
    fn level_rises_and_falls_only_at_the_edges() {
        let fades = ClipFades::new(seconds(2.0), seconds(1.0));
        let levels =
            [0.0, 1.0, 2.0, 5.0, 9.5, 10.0].map(|at| fades.level_at(seconds(at), seconds(10.0)));
        assert_eq!(levels, [0.0, 0.5, 1.0, 1.0, 0.5, 0.0]);
        let steady = ClipFades::default().level_at(Time::ZERO, seconds(10.0));
        assert_eq!(steady, 1.0);
    }

    #[test]
    fn long_fades_never_overlap() {
        let fades = ClipFades::new(seconds(8.0), seconds(8.0)).fitted(seconds(10.0));
        assert_eq!(fades, ClipFades::new(seconds(8.0), seconds(2.0)));
    }
}
