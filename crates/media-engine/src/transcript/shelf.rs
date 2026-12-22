//! Готовые тексты на диске: у каждого файла своя папка, у каждого участка свой JSON.
use super::{Listener, Section, Spoken, VERSION};
use crate::{
    error::{EngineError, Result},
    fingerprint::Fingerprint,
    time::MediaTime,
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
struct SpokenFile {
    start: i64,
    end: i64,
    text: String,
    language: String,
    is_doubtful: bool,
}

/// Папка с текстами одного файла, услышанными одной моделью.
pub(super) struct TextFolder(PathBuf);

impl TextFolder {
    pub(super) fn of(source: &Path, listener: &Listener) -> Result<Self> {
        let mut name = Fingerprint::of_file(source)?;
        name.add(listener.model.as_bytes());
        name.add(&VERSION.to_le_bytes());
        Ok(Self(listener.shelf.join(name.name())))
    }

    fn path(&self, section: Section) -> PathBuf {
        self.0.join(format!("{:06}.json", section.0))
    }

    /// `None`: этого участка ещё нет.
    pub(super) fn read(&self, section: Section) -> Option<Vec<Spoken>> {
        let path = self.path(section);
        let read = fs::read(&path)
            .and_then(|bytes| Ok(serde_json::from_slice::<Vec<SpokenFile>>(&bytes)?));
        match read {
            Ok(phrases) => Some(phrases.into_iter().map(from_file).collect()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                // Испорченный текст просто услышат заново и запишут поверх.
                eprintln!("Текст {} не прочитан: {error}", path.display());
                None
            }
        }
    }

    /// Кладёт участок на место целиком или никак.
    pub(super) fn write(&self, section: Section, spoken: &[Spoken]) -> Result<()> {
        let phrases: Vec<_> = spoken.iter().map(to_file).collect();
        let draft = self
            .0
            .join(format!("{:06}.{}.draft", section.0, std::process::id()));
        let written = fs::create_dir_all(&self.0)
            .and_then(|()| fs::write(&draft, serde_json::to_vec(&phrases)?))
            .and_then(|()| fs::rename(&draft, self.path(section)));
        written.map_err(|error| {
            // Черновик мог и не появиться: главная причина уже известна.
            let _ = fs::remove_file(&draft);
            EngineError::Output {
                path: self.0.clone(),
                reason: error.to_string(),
            }
        })
    }
}

fn to_file(spoken: &Spoken) -> SpokenFile {
    SpokenFile {
        start: spoken.start.ticks(),
        end: spoken.end.ticks(),
        text: spoken.text.clone(),
        language: spoken.language.clone(),
        is_doubtful: spoken.is_doubtful,
    }
}

fn from_file(file: SpokenFile) -> Spoken {
    Spoken {
        start: MediaTime::from_ticks(file.start),
        end: MediaTime::from_ticks(file.end),
        text: file.text,
        language: file.language,
        is_doubtful: file.is_doubtful,
    }
}
