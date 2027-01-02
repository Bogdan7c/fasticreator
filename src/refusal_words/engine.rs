//! Слова об отказах движка и его помощников.
use crate::engine::{helper_channel::HelperFailure, refusal::EngineRefusal};
use media_engine::error::EngineError;

/// Что пошло не так при показе или звуке.
pub(crate) fn engine_error_text(error: &EngineError) -> String {
    engine_refusal_text(&error.into())
}

/// Почему помощник не доделал работу.
pub(crate) fn helper_failure_text(failure: &HelperFailure) -> String {
    match failure {
        HelperFailure::Engine(refusal) => engine_refusal_text(refusal),
        HelperFailure::MissingFiles(files) => format!("Missing files: {}", files.join(", ")),
        HelperFailure::Told(reason) => reason.clone(),
    }
}

/// Пропавшие исходники человеку называют поимённо и все сразу.
pub(crate) fn missing_files_text(names: &[String]) -> String {
    format!("Missing files: {}", names.join(", "))
}

pub(super) fn engine_refusal_text(refusal: &EngineRefusal) -> String {
    let words = match refusal {
        EngineRefusal::FileMissing { file } => return format!("File not found: {file}"),
        EngineRefusal::CannotOpen { file } => return format!("Cannot open {file}"),
        EngineRefusal::NoPicture { file } => return format!("No picture in {file}"),
        EngineRefusal::NoSound { file } => return format!("No sound in {file}"),
        EngineRefusal::CannotDecode { file } => return format!("Cannot decode {file}"),
        EngineRefusal::FileChanged { file } => {
            return format!("{file} was replaced while it was being read. Try again.");
        }
        EngineRefusal::BrokenEffect { effect } => {
            return format!("There is a mistake in the effect {effect}.");
        }
        EngineRefusal::NoSoundOutput => "No sound output: check the audio device.",
        EngineRefusal::NoMicrophone => "No microphone: check the sound settings.",
        EngineRefusal::MicrophoneLate => {
            "The disk or the microphone took too long to answer, so the microphone stayed off. Try again."
        }
        EngineRefusal::MicrophoneSilent => {
            "The microphone does not answer. Check that it is connected, then try again."
        }
        EngineRefusal::GraphicsCard => "The graphics card could not draw this frame.",
        EngineRefusal::Physics => {
            "The physics could not be calculated, so falling objects would have stood still. Try again."
        }
        EngineRefusal::PhysicsLost => {
            "The kept physics next to the project was lost or damaged while the video was being written, so the video was not saved. Export it again: the physics will be calculated anew."
        }
        EngineRefusal::NeuralNetwork => "The graphics card could not clean this voice.",
        EngineRefusal::Filter => "An effect could not be applied.",
        EngineRefusal::NotWritten => "Export failed.",
        EngineRefusal::PlaceTaken { file } => {
            return format!(
                "Another {file} appeared in the folder meanwhile, so it was left alone. Export again to \
                 replace it, or choose another name."
            );
        }
        EngineRefusal::FolderChanged => "The folder for this file was moved or replaced.",
        EngineRefusal::OverSource => "The open project uses this file, so it was not replaced.",
        EngineRefusal::FileSilent { file } => {
            return format!(
                "“{file}” does not answer or cannot be read, so the video was not saved: it could have replaced a \
                 file of your project. Check that disk, then export again."
            );
        }
        EngineRefusal::NotPlayable => "This project cannot be played.",
        EngineRefusal::NothingToTrack => {
            "There is too little detail here to track. Draw a box around a more distinct part."
        }
        EngineRefusal::SurfaceChanges => {
            "The surface itself changes here, so what passes in front of it cannot be told apart."
        }
        EngineRefusal::HelperSilent => {
            "The exporter stopped answering and was closed. Check the disk and the graphics driver, then try again."
        }
        EngineRefusal::EditorSilent => {
            "The video was written, but the editor did not confirm putting it in place, so it was not saved. Try again."
        }
        EngineRefusal::ExportCrashed => {
            "The editor hit a problem while writing this video and stopped it. The project is safe. Try again."
        }
        EngineRefusal::FilmBusy => {
            "This object is still being cut out by another copy of the editor. Wait for it to finish, then try again."
        }
        EngineRefusal::FilmDamaged => {
            "The saved mask is damaged on the disk. Cut the object out again."
        }
        EngineRefusal::VideoBlockSpent => {
            "The video encoder was not started, because it could have hung the graphics card. Nothing was written. Try again."
        }
        EngineRefusal::NotCutOut { clip, .. } => {
            return format!(
                "The object on “{clip}” is not cut out on every frame, and its background would come back. Select this clip, \
                 let its mask finish, then try again."
            );
        }
        EngineRefusal::NotCovered { clip, .. } => {
            return format!(
                "What passes in front of “{clip}” is not ready, and in the file the clip would lie on top of it. Select this clip, let it \
                 finish, then try again."
            );
        }
        EngineRefusal::NotSteadied { clip, .. } => {
            return format!(
                "“{clip}” is not stabilized yet, and in the file it would shake. Select this clip, let its stabilization finish, or turn it off, \
                 then try again."
            );
        }
        EngineRefusal::Cancelled => "Cancelled.",
    };
    words.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::mask_making::refusal_in,
        model::{
            project::{ClipSpec, Project, TrackKind},
            time::{TICKS_PER_SECOND, Time, TimeRange},
        },
        test_support::DirectEdits as _,
    };
    use media_engine::error::StreamKind;

    /// Путь отказа тот же, что у настоящего: помощник пишет строку, окно её читает и показывает слова.
    #[test]
    fn a_refusal_of_the_helper_is_shown_in_the_same_words_as_one_of_the_window() {
        let path = || "/films/день рождения.mov".into();
        let reason = || "corrupt header".to_owned();
        let cases = [
            (
                EngineError::SourceMissing(path()),
                "File not found: день рождения.mov",
            ),
            (
                EngineError::Decode {
                    path: path(),
                    reason: reason(),
                },
                "Cannot decode день рождения.mov",
            ),
            (
                EngineError::NoStream {
                    path: path(),
                    kind: StreamKind::Audio,
                },
                "No sound in день рождения.mov",
            ),
            (
                EngineError::Gpu(reason().into()),
                "The graphics card could not draw this frame.",
            ),
            (EngineError::Encode(reason()), "Export failed."),
            (
                EngineError::FilmDamaged(path()),
                "The saved mask is damaged on the disk. Cut the object out again.",
            ),
        ];
        for (error, words) in cases {
            let line = serde_json::to_string(&HelperFailure::from(&error)).unwrap();
            assert!(
                !line.contains("corrupt"),
                "подробности остаются в журнале: {line}"
            );
            let heard: HelperFailure = serde_json::from_str(&line).unwrap();
            assert_eq!(helper_failure_text(&heard), words);
            assert_eq!(engine_error_text(&error), words);
        }
    }

    /// Готовый файл с неготовой маской вернул бы убранный фон. Человек слышит, на каком клипе дело, а не номер.
    #[test]
    fn a_mask_that_is_not_ready_is_told_by_the_name_of_its_clip() {
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Text, "T1");
        let range = TimeRange::new(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND)).unwrap();
        let clip = project
            .add_clip(track, ClipSpec::text("Dancer", "Dancer", range))
            .unwrap();
        let words = |error: EngineError| {
            let refusal = refusal_in(&project, &error);
            let line = serde_json::to_string(&HelperFailure::Engine(refusal)).unwrap();
            let heard: HelperFailure = serde_json::from_str(&line).unwrap();
            helper_failure_text(&heard)
        };
        let clip = clip.value();
        let cut = words(EngineError::NotCutOut { clip });
        assert!(
            cut.starts_with("The object on “Dancer” is not cut out"),
            "{cut}"
        );
        let covered = words(EngineError::NotCovered { clip });
        assert!(
            covered.starts_with("What passes in front of “Dancer” is not ready"),
            "{covered}"
        );
        let shaky = words(EngineError::NotSteadied { clip });
        assert!(
            shaky.starts_with("“Dancer” is not stabilized yet"),
            "{shaky}"
        );
    }

    /// Пропавшие исходники человеку называют поимённо и все сразу.
    #[test]
    fn every_missing_file_is_named_to_the_person() {
        let files = ["день рождения.mov", "song.mp3"].map(str::to_owned);
        let failure = HelperFailure::MissingFiles(files.into());
        let line = serde_json::to_string(&failure).unwrap();
        let heard: HelperFailure = serde_json::from_str(&line).unwrap();
        let words = helper_failure_text(&heard);
        assert_eq!(words, "Missing files: день рождения.mov, song.mp3");
    }

    /// Файл с именем не в UTF-8 тоже называют: помощник не имеет права замолчать из-за имени.
    #[cfg(unix)]
    #[test]
    fn a_file_with_a_broken_name_is_still_told() {
        use std::os::unix::ffi::OsStrExt as _;
        let name = std::ffi::OsStr::from_bytes(b"/films/\xff.mov");
        let error = EngineError::SourceMissing(name.into());
        let line = serde_json::to_string(&HelperFailure::from(&error)).unwrap();
        let heard: HelperFailure = serde_json::from_str(&line).unwrap();
        assert_eq!(helper_failure_text(&heard), "File not found: \u{fffd}.mov");
    }
}
