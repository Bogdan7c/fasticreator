//! Где лежит то, что движок посчитал впрок: очищенный звук и накидки. Всё это кеш: его можно
//! удалить, и он посчитается снова.
use super::cache_folder::cache_folder;
use media_engine::timeline::{VeilShelf, VoiceShelf};
#[cfg(test)]
use std::path::Path;

const VOICES_FOLDER: &str = "clean-voices";
const VEILS_FOLDER: &str = "veils";

#[derive(Clone, Debug)]
pub(crate) struct Shelves {
    pub(crate) voices: VoiceShelf,
    pub(crate) veils: VeilShelf,
}

impl Shelves {
    /// Полки программы.
    pub(crate) fn of_system() -> Self {
        Self {
            voices: VoiceShelf::new(cache_folder(VOICES_FOLDER)),
            veils: VeilShelf::new(cache_folder(VEILS_FOLDER)),
        }
    }

    /// Обе полки в одной папке.
    #[cfg(test)]
    pub(crate) fn within(folder: impl AsRef<Path>) -> Self {
        let folder = folder.as_ref();
        Self {
            voices: VoiceShelf::new(folder.join(VOICES_FOLDER)),
            veils: VeilShelf::new(folder.join(VEILS_FOLDER)),
        }
    }
}
