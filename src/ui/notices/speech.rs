//! Тексты о распознавании речи и о моделях для него.
use super::engine_error_text;
use crate::model::time::Time;
use media_engine::error::EngineError;
use model_store::{Model, StoreError, Terms};
use std::path::Path;

pub(crate) const SPEECH_ABOUT: &str = "Turns the speech in your clips into text. \
     It runs on your graphics card: nothing leaves this computer.";
pub(crate) const NO_SPEECH_CLIPS: &str = "Put a clip with speech on the timeline first.";
pub(crate) const ONLY_MUSIC: &str = "All sound here looks like music. \
     If someone speaks in it, open the icon in the track header and choose Voice.";
pub(crate) const NO_SPEECH_HEARD: &str = "No speech was found in these clips.";
pub(crate) const DOUBTFUL_LINE: &str = "Hard to hear: check this line.";
pub(crate) const WORDS_HAVE_MOVED: &str = "These words have moved. Select them again.";
pub(crate) const WORDS_ALREADY_CUT: &str = "These words are already cut.";
pub(crate) const STARTING_MODEL: &str = "Getting the model ready…";
pub(crate) const CHECKING_MODEL: &str = "Checking the model…";

pub(crate) fn model_downloads_once(bytes: u64) -> String {
    format!(
        "The model is downloaded once ({}), then it works offline.",
        size_text(bytes)
    )
}

pub(crate) fn tracking_model_offer(bytes: u64) -> String {
    format!(
        "Smart tracking finds the object again after it was hidden and snaps to flat surfaces. \
         It is downloaded once ({}), then it works offline.",
        size_text(bytes)
    )
}

/// Чем хороша модель и что её лицензия позволяет. Запрет зарабатывать сказан прямо: его легко нарушить нечаянно.
pub(crate) fn model_terms(model: &Model) -> String {
    let license = format!("{}. License: {}.", model.about, model.license);
    match model.terms {
        Terms::AnyUse => license,
        Terms::NonCommercial => format!(
            "{license} Non-commercial use only: its author does not allow using it in videos \
             you earn money from."
        ),
    }
}

pub(crate) fn object_model_offer(bytes: u64) -> String {
    format!(
        "Object masks cut people and things out of the whole clip, hair included. \
         The networks are downloaded once ({}), then they work offline.",
        size_text(bytes)
    )
}

/// Распознавать уже есть чем, не хватает модели, которая ставит слова на места.
pub(crate) fn word_model_downloads_once(bytes: u64) -> String {
    format!(
        "Word timing needs one more download ({}), then it works offline.",
        size_text(bytes)
    )
}

pub(crate) fn subtitles_saved(file: &Path) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    format!("Subtitles saved: {}", name.to_string_lossy())
}

pub(crate) fn subtitles_name_taken(file: &Path) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    let name = name.to_string_lossy();
    format!("{name} already exists. Choose it again to replace it, or type another name.")
}

pub(crate) fn subtitles_not_saved(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => {
            "The subtitles were not saved: this folder is read-only.".to_owned()
        }
        std::io::ErrorKind::StorageFull => {
            "The subtitles were not saved: the disk is full.".to_owned()
        }
        _ => format!("The subtitles were not saved: {error}"),
    }
}

/// Сколько слов выделено и сколько они звучат.
pub(crate) fn selected_words(count: usize, length: Time) -> String {
    let words = if count == 1 { "word" } else { "words" };
    format!("{count} {words} · {:.1} s", length.as_secs_f64())
}

/// Сколько мест можно укоротить и что это даст.
pub(crate) fn gaps_found(count: usize, shorter: Time) -> String {
    if count == 0 {
        return "Nothing to shorten".to_owned();
    }
    let places = if count == 1 { "place" } else { "places" };
    format!("{count} {places} · −{:.1} s", shorter.as_secs_f64())
}

pub(crate) fn gaps_shortened(count: usize, shorter: Time) -> String {
    let places = if count == 1 { "place" } else { "places" };
    let shorter = shorter.as_secs_f64();
    format!("Shortened {count} {places}: the video is {shorter:.1} s shorter.")
}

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

pub(crate) fn downloaded_text(done: u64, total: u64) -> String {
    format!("{} of {}", size_text(done), size_text(total))
}

pub(crate) fn speech_error_text(error: &EngineError) -> String {
    match error {
        EngineError::Neural(_) => "The speech model could not run on the graphics card. \
             Close other programs that use it, or choose a smaller model."
            .to_owned(),
        other => engine_error_text(other),
    }
}

pub(crate) fn store_error_text(error: &StoreError) -> String {
    match error {
        StoreError::Network { .. } => "The download stopped: check the internet connection. \
             It continues from the same place."
            .to_owned(),
        StoreError::Damaged(_) => {
            "The downloaded model was damaged and has been deleted. Download it again.".to_owned()
        }
        StoreError::NoSpace { needed, free } => format!(
            "Not enough disk space: {} needed, {} free.",
            size_text(*needed),
            size_text(*free)
        ),
        StoreError::Busy => {
            "Another Fasticreator window is already downloading this model.".to_owned()
        }
        StoreError::Disk { source, .. } => format!("The model could not be saved: {source}"),
    }
}

#[cfg(test)]
mod tests {
    use super::size_text;

    #[test]
    fn sizes_are_short_and_never_say_a_thousand_megabytes() {
        let sizes = [3_100_000_000, 1_617_824_864, 999_600_000, 431_200_000, 0];
        let texts = ["3.1 GB", "1.6 GB", "1.0 GB", "431 MB", "0 MB"];
        assert_eq!(sizes.map(size_text), texts);
    }
}
