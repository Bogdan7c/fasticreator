//! Отказы служб словами: почему заказанная работа кончилась ничем.
use super::{core_refusal_text, engine::engine_refusal_text, media, objects};
use crate::{engine::refusal::EngineRefusal, session::services::ahead::physics::waiting};
use kernel::reasons;
use operations::reasons::{MEDIA_HAS_NO_PICTURE, MEDIA_TOO_SHORT};
use protocol::{Refusal, Value};

/// Размер так, как его пишут магазины и диспетчеры файлов: в десятичных единицах.
pub(crate) fn size_text(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1e6;
    // Граница ниже тысячи: иначе 999,6 показалось бы как «1000 MB».
    if megabytes >= 999.5 {
        format!("{:.1} GB", megabytes / 1e3)
    } else {
        format!("{megabytes:.0} MB")
    }
}

/// Пока считали, человек сам решил, каким быть тому, что хотели заменить. Чему именно, называет служба.
fn target_changed_text(refusal: &Refusal) -> &'static str {
    let changed = refusal.details.get("changed").and_then(Value::as_array);
    let first = changed.and_then(|own| own.first()).and_then(Value::as_str);
    match first {
        Some("correction") => {
            "The color correction was changed or removed meanwhile, so it was left as you made it. Press Match color to replace it."
        }
        Some("output") => {
            "The output volume was set meanwhile, so it was left as you made it. Press Balance sound to replace it."
        }
        Some(ducking) if ducking.ends_with("/ducking") => {
            "“Quieter under voice” was changed on a track meanwhile, so nothing was changed. Press Balance sound to replace it."
        }
        Some(track) if track.starts_with("track:") => {
            "The volume of a track was set meanwhile, so nothing was changed. Press Balance sound to replace it."
        }
        Some(clip) if clip.starts_with("clip:") => {
            "Even voice was changed on a clip meanwhile, so nothing was changed. Press Balance sound to replace it."
        }
        Some("object") => "The object was shown anew meanwhile, so it was left as you made it.",
        Some("path") => {
            "The path has changed meanwhile, so it was left alone. Press Track again to look for it anew."
        }
        Some("follow") => {
            "It was attached to something else meanwhile, so it was left as you made it."
        }
        _ => "This was changed meanwhile, so it was left as you made it. Ask again to replace it.",
    }
}

/// `subject` — имя файла или клипа, о котором отказ. В самом отказе только номер, а имя по нему находит тот, у кого открыт проект.
pub(crate) fn work_refusal_text(refusal: &Refusal, subject: Option<&str>) -> String {
    let number = |name: &str| refusal.details.get(name).and_then(Value::as_u64);
    let is_true = |name: &str| refusal.details.get(name) == Some(&Value::Bool(true));
    // Подробность системы или движка: она без путей и имён файлов.
    let told = refusal.details.get("why").and_then(Value::as_str);
    let why = told.map(|why| format!(": {}", why.replace('_', " ")));
    let why = why.unwrap_or_default();
    let words = match refusal.reason.as_deref() {
        Some(reasons::SOUND_SILENT) => "There is nothing to hear yet.",
        Some(reasons::ENGINE_FAILED) => {
            let known = told.and_then(|name| EngineRefusal::named(name, subject));
            return known.map_or_else(
                || format!("The engine could not do this{why}."),
                |known| engine_refusal_text(&known),
            );
        }
        Some(reasons::EXECUTORS_STUCK) => {
            "The editor is still waiting for a disk that does not answer. Check it and try again."
        }
        Some(reasons::JOB_TARGET_CHANGED) => target_changed_text(refusal),
        Some(reasons::JOB_SILENT) => {
            let seconds = number("seconds").unwrap_or_default();
            return format!(
                "The disk or the network gave no answer for {seconds} seconds, and this was stopped. Check it and try again."
            );
        }
        Some(reasons::TOO_MANY_ORDERS) => {
            "Too many requests are waiting for a disk. Try again when they finish."
        }
        Some(reasons::PLACE_TAKEN) => {
            "Another file is already there. It was left as it is, and nothing was saved."
        }
        Some(reasons::HELPER_NOT_STARTED) => {
            return format!("A helper program could not start{why}.");
        }
        Some(reasons::CRASHED) => "This work has failed inside the editor. The project is intact.",
        Some(reasons::MODEL_NETWORK) => {
            "The download stopped: check the internet connection. It continues from the same place."
        }
        Some(reasons::MODEL_DAMAGED) => {
            "The downloaded model was damaged and has been deleted. Download it again."
        }
        Some(reasons::MODEL_NO_SPACE) => {
            let [needed, free] = ["needed", "free"].map(|name| number(name).unwrap_or_default());
            let (needed, free) = (size_text(needed), size_text(free));
            return format!("Not enough disk space: {needed} needed, {free} free.");
        }
        Some(reasons::MODEL_BUSY) => {
            "Another Fasticreator window is already downloading this model."
        }
        Some(reasons::MODEL_NOT_STORED) => return format!("The model could not be saved{why}."),
        Some(reasons::RESULT_NOT_STORED) => return format!("The result could not be saved{why}."),
        // Не отказ, а предупреждение в итоге готовой работы.
        Some(reasons::REPLACEMENT_UNCONFIRMED) => {
            return format!(
                "The file was replaced, but the disk did not confirm it{why}. Check the file before you unplug the disk."
            );
        }
        Some(reasons::PROXY_NOT_WRITTEN) => "Proxies cannot be written this way.",
        Some(reasons::TRIAL_BROKE) => {
            return format!("The check did not finish{why}. Nothing is known yet: try again.");
        }
        Some(reasons::PIECE_NOT_WRITTEN) => "These frames could not be prepared ahead.",
        Some(reasons::NOTHING_WAITS) => {
            "This request is no longer waiting: it is done or was taken back."
        }
        Some(reasons::FRAMES_ARE_OFF) => {
            "Rendering ahead is off. Turn it on in Settings › Render cache."
        }
        Some(reasons::PROJECT_NOT_NAMED) => {
            "Save the project first: this is kept next to its file."
        }
        Some(reasons::PHYSICS_NOTHING) => "Nothing here falls, flows or ripples.",
        Some(reasons::PHYSICS_NOT_WHOLE) => return not_whole_text(refusal),
        Some(reasons::PHYSICS_NEEDED_ELSEWHERE) => {
            "Another variant, format or look of this project uses the same kept physics."
        }
        Some(reasons::PHYSICS_CHANGED) => {
            "The physics has changed since you were asked, so nothing was deleted. Check it and remove it again."
        }
        Some(reasons::PHYSICS_FOLDER_BUSY) => {
            "Another window is busy with the kept physics next to this project. Try again in a moment."
        }
        Some(reasons::PHYSICS_NOT_BROUGHT) if is_true("is_absent") => {
            "The folder of the former project file is not there, so its kept physics was not brought. If it is on another disk, connect the disk and try again. If it is gone, keep the physics with this project anew."
        }
        Some(reasons::PHYSICS_NOT_BROUGHT) => {
            return format!(
                "The kept physics next to the former project file could not be read{why}. It is still there."
            );
        }
        Some(reasons::FILE_OPEN_ELSEWHERE | reasons::FILE_LOCK_UNREADABLE) => {
            "This project is open somewhere else, and only that window may change the files next to it. Save the project under another name first."
        }
        Some(reasons::PHYSICS_NOT_REMOVED) => {
            return format!("The kept physics could not be deleted{why}.");
        }
        Some(reasons::JOB_FORGOTTEN | reasons::JOB_EXECUTOR_LOST) => {
            "Nobody knows how this work ended. Check the result before you start it again."
        }
        reason => {
            if let Some(text) = media::told_in_full(refusal) {
                return text;
            }
            let own = reason.and_then(|reason| {
                let own = media::words_for(reason);
                own.or_else(|| objects::words_for(reason))
            });
            own.unwrap_or_else(|| core_refusal_text(refusal))
        }
    };
    words.to_owned()
}

/// Почему файл `file` не встал на место потерянного.
pub(crate) fn not_relinked_text(file: &str, refusal: &Refusal) -> String {
    let why = match refusal.reason.as_deref() {
        Some(MEDIA_HAS_NO_PICTURE) => "it has no picture.",
        Some(reasons::MEDIA_HAS_NO_SOUND) => "it has no sound.",
        Some(reasons::MEDIA_OTHER_KIND) => "a still image and a video cannot replace each other.",
        Some(MEDIA_TOO_SHORT) => "it is shorter than the part used in the project.",
        Some(reasons::MEDIA_FILE_CHANGED) => "it changed while it was being read. Try again.",
        Some(reasons::MEDIA_FILE_MISSING) => {
            return format!("{file}: The media source is missing.");
        }
        Some(reasons::MEDIA_FILE_UNREADABLE) => {
            return format!("{file}: The media data could not be read.");
        }
        _ => return format!("{file}: {}", work_refusal_text(refusal, Some(file))),
    };
    format!("{file} cannot replace this media: {why}")
}

/// Пока файл проверяли, источник убрали или ему нашли другой файл.
pub(crate) fn relinked_meanwhile_text(file: &str) -> String {
    format!("{file} was not used: this media has changed meanwhile.")
}

/// Физику не сохранили: чего-то, от чего зависит падение, нет и само не появится.
fn not_whole_text(refusal: &Refusal) -> String {
    let word = |name: &str| refusal.details.get(name).and_then(Value::as_str);
    let clip = word("clip_name").map_or_else(|| "this clip".to_owned(), |own| format!("“{own}”"));
    let is_cover = word("what") == Some("cover");
    let (needs, makes) = if is_cover {
        ("what passes in front of", "let the editor find it")
    } else {
        ("the outline of", "cut the object out")
    };
    let (trouble, advice) = match word("why") {
        Some(waiting::FILE_MISSING) => {
            let file = word("media_name").unwrap_or("one of the files");
            (
                format!("“{file}” is not on the disk, and things here meet its outline"),
                "Put the file back or point the project to it".to_owned(),
            )
        }
        Some(waiting::FAILED) => (
            format!("The physics depends on {needs} {clip}, and that did not work out"),
            "Select the clip to see why".to_owned(),
        ),
        Some(waiting::LOST) => (
            format!(
                "The physics depends on {needs} {clip}, and the saved one has disappeared from the disk"
            ),
            format!("Select the clip and {makes} again"),
        ),
        _ => (
            format!("The physics depends on {needs} {clip}, and it is not being prepared"),
            format!("Select the clip and {makes}"),
        ),
    };
    format!("{trouble}. Nothing was saved. {advice}, then try again.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::RefusalCode;

    #[test]
    fn sizes_are_short_and_never_say_a_thousand_megabytes() {
        let sizes = [3_100_000_000, 1_617_824_864, 999_600_000, 431_200_000, 0];
        let texts = ["3.1 GB", "1.6 GB", "1.0 GB", "431 MB", "0 MB"];
        assert_eq!(sizes.map(size_text), texts);
    }

    #[test]
    fn every_reason_of_a_service_has_its_own_words() {
        let told = |reason| {
            let refusal = Refusal::new(RefusalCode::Failed).because(reason);
            let refusal = refusal.with("why", "permission denied");
            refusal
                .with("seconds", 30)
                .with("needed", 2_000_000_000_u64)
                .with("free", 5_000_000)
        };
        let common = core_refusal_text(&Refusal::new(RefusalCode::Failed));
        let mut texts = Vec::new();
        for reason in [
            reasons::SOUND_SILENT,
            reasons::ENGINE_FAILED,
            reasons::EXECUTORS_STUCK,
            reasons::JOB_SILENT,
            reasons::TOO_MANY_ORDERS,
            reasons::PLACE_TAKEN,
            reasons::HELPER_NOT_STARTED,
            reasons::CRASHED,
            reasons::MODEL_NETWORK,
            reasons::MODEL_DAMAGED,
            reasons::MODEL_NO_SPACE,
            reasons::MODEL_BUSY,
            reasons::MODEL_NOT_STORED,
            reasons::RESULT_NOT_STORED,
            reasons::REPLACEMENT_UNCONFIRMED,
            reasons::JOB_FORGOTTEN,
            reasons::PHYSICS_NOTHING,
            reasons::PHYSICS_NOT_WHOLE,
            reasons::PHYSICS_NOT_REMOVED,
            reasons::PHYSICS_NEEDED_ELSEWHERE,
            reasons::PHYSICS_NOT_BROUGHT,
            reasons::PHYSICS_CHANGED,
            reasons::PHYSICS_FOLDER_BUSY,
            reasons::TRIAL_BROKE,
        ] {
            texts.push(work_refusal_text(&told(reason), None));
        }
        for reason in [
            MEDIA_HAS_NO_PICTURE,
            reasons::MEDIA_HAS_NO_SOUND,
            reasons::MEDIA_OTHER_KIND,
            MEDIA_TOO_SHORT,
            reasons::MEDIA_FILE_MISSING,
            reasons::MEDIA_FILE_UNREADABLE,
            reasons::MEDIA_FILE_CHANGED,
        ] {
            texts.push(not_relinked_text("a.mp4", &told(reason)));
        }
        for (place, text) in texts.iter().enumerate() {
            assert!(!text.contains(common), "{text}");
            assert!(!texts[..place].contains(text), "{text}");
        }
        assert!(texts.contains(&"Not enough disk space: 2.0 GB needed, 5 MB free.".to_owned()));
        assert!(texts.contains(&"The model could not be saved: permission denied.".to_owned()));
        assert!(texts.iter().any(|text| text.contains("for 30 seconds")));
    }

    /// Отказ движка звучит теми же словами, что и у показа: файл назван, если его узнали.
    #[test]
    fn a_failure_of_the_engine_names_its_file() {
        let told = |why: &str, subject| {
            let refusal = Refusal::new(RefusalCode::Failed).because(reasons::ENGINE_FAILED);
            work_refusal_text(&refusal.with("why", why), subject)
        };
        let file = Some("interview.mp4");
        assert_eq!(told("no_sound", file), "No sound in interview.mp4");
        assert_eq!(told("file_missing", file), "File not found: interview.mp4");
        assert_eq!(
            told("cannot_open", None),
            "The engine could not do this: cannot open."
        );
        assert_eq!(
            told("graphics_card", None),
            "The graphics card could not draw this frame."
        );
    }
}
