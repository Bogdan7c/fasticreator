//! Правка отдельных настроек проекта. Называет только то, что поменяли: остальное остаётся таким, каким его застанет
//! исполнение.
use super::{AudioSettings, FrameRate, FrameSize, KeepEnds, ProjectSettings};
use crate::model::{
    difference::Property,
    error::ModelError,
    motion_blur::{BlurSamples, MotionBlur, ShutterAngle},
    sound_mix::Volume,
};

/// Одна настройка и её новое значение.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SettingsEdit {
    FrameSize(FrameSize),
    FrameRate(FrameRate),
    /// Частота звука в герцах.
    SampleRate(u32),
    Channels(u16),
    /// Общая громкость проекта.
    Master(Volume),
    /// Потолок пиков.
    Ceiling(Volume),
    KeepEnds(KeepEnds),
    /// Смазаны ли клипы, которые движутся по кадру.
    BlursMotion(bool),
    ShutterAngle(ShutterAngle),
    BlurSamples(BlurSamples),
}

impl SettingsEdit {
    /// Что правка меняет.
    pub const fn property(&self) -> Property {
        Property::Field(match self {
            Self::FrameSize(_) => "frame_size",
            Self::FrameRate(_) => "frame_rate",
            Self::SampleRate(_) => "sample_rate",
            Self::Channels(_) => "channels",
            Self::Master(_) => "master",
            Self::Ceiling(_) => "ceiling",
            Self::KeepEnds(_) => "keep_ends",
            Self::BlursMotion(_) => "blurs_motion",
            Self::ShutterAngle(_) => "shutter_angle",
            Self::BlurSamples(_) => "blur_samples",
        })
    }
}

impl ProjectSettings {
    /// Правки, после которых настройки `before` становятся этими. Одинаковое в них не попадает.
    pub fn edits_since(self, before: Self) -> Vec<SettingsEdit> {
        // Перечислены все поля: забытое новое поле не соберётся.
        let Self {
            frame_size,
            // Кадр материала выбирают не настройкой: его ставит показ в другом формате.
            material_frame: _,
            frame_rate,
            audio:
                AudioSettings {
                    sample_rate_hz,
                    channels,
                    master,
                    ceiling,
                },
            keep_ends,
            motion_blur:
                MotionBlur {
                    enabled,
                    angle,
                    samples,
                },
        } = self;
        [
            (frame_size != before.frame_size).then_some(SettingsEdit::FrameSize(frame_size)),
            (frame_rate != before.frame_rate).then_some(SettingsEdit::FrameRate(frame_rate)),
            (sample_rate_hz != before.audio.sample_rate_hz)
                .then_some(SettingsEdit::SampleRate(sample_rate_hz)),
            (channels != before.audio.channels).then_some(SettingsEdit::Channels(channels)),
            (master != before.audio.master).then_some(SettingsEdit::Master(master)),
            (ceiling != before.audio.ceiling).then_some(SettingsEdit::Ceiling(ceiling)),
            (keep_ends != before.keep_ends).then_some(SettingsEdit::KeepEnds(keep_ends)),
            (enabled != before.motion_blur.enabled).then_some(SettingsEdit::BlursMotion(enabled)),
            (angle != before.motion_blur.angle).then_some(SettingsEdit::ShutterAngle(angle)),
            (samples != before.motion_blur.samples).then_some(SettingsEdit::BlurSamples(samples)),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Те же настройки после одной правки.
    pub(crate) fn with_edit(self, edit: SettingsEdit) -> Result<Self, ModelError> {
        let (audio, blur) = (self.audio, self.motion_blur);
        let in_format = |sample_rate_hz, channels| {
            let changed = AudioSettings::new(sample_rate_hz, channels)?;
            Ok(self.with_audio(changed.with_output_of(audio)))
        };
        Ok(match edit {
            SettingsEdit::FrameSize(size) => self.with_frame_size(size),
            SettingsEdit::FrameRate(rate) => self.with_frame_rate(rate),
            SettingsEdit::SampleRate(rate) => return in_format(rate, audio.channels),
            SettingsEdit::Channels(channels) => return in_format(audio.sample_rate_hz, channels),
            SettingsEdit::Master(volume) => self.with_audio(audio.with_master(volume)),
            SettingsEdit::Ceiling(volume) => self.with_audio(audio.with_ceiling(volume)),
            SettingsEdit::KeepEnds(ends) => self.with_keep_ends(ends),
            SettingsEdit::BlursMotion(enabled) => {
                self.with_motion_blur(MotionBlur { enabled, ..blur })
            }
            SettingsEdit::ShutterAngle(angle) => {
                self.with_motion_blur(MotionBlur { angle, ..blur })
            }
            SettingsEdit::BlurSamples(samples) => {
                self.with_motion_blur(MotionBlur { samples, ..blur })
            }
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn all_changed() -> ProjectSettings {
        let audio = AudioSettings::new(44_100, 1).unwrap();
        let audio = audio
            .with_master(Volume::from_db(-3.0))
            .with_ceiling(Volume::from_db(-1.0));
        ProjectSettings::new(
            FrameSize::new(1080, 1920).unwrap(),
            FrameRate::whole(25).unwrap(),
            audio,
        )
        .with_keep_ends(KeepEnds::Everything)
        .with_motion_blur(MotionBlur {
            enabled: !MotionBlur::default().enabled,
            angle: ShutterAngle::new(90),
            samples: BlurSamples::new(5),
        })
    }

    fn edited(settings: ProjectSettings, edits: &[SettingsEdit]) -> ProjectSettings {
        let mut edits = edits.iter();
        let done = edits.try_fold(settings, |settings, edit| settings.with_edit(*edit));
        done.unwrap()
    }

    #[test]
    fn edits_carry_every_setting_both_ways() {
        let (usual, changed) = (ProjectSettings::default(), all_changed());
        for (before, after) in [(usual, changed), (changed, usual)] {
            let edits = after.edits_since(before);
            assert_eq!(edits.len(), 10, "{edits:?}");
            assert_eq!(edited(before, &edits), after);
            // По одной они чужого не трогают: порядок ничего не решает.
            let backwards: Vec<_> = edits.into_iter().rev().collect();
            assert_eq!(edited(before, &backwards), after);
        }
        assert_eq!(changed.edits_since(changed), []);
    }

    #[test]
    fn an_impossible_sound_is_refused() {
        let settings = ProjectSettings::default();
        for edit in [SettingsEdit::SampleRate(0), SettingsEdit::Channels(0)] {
            assert_eq!(settings.with_edit(edit), Err(ModelError::ZeroAudioFormat));
        }
    }
}
