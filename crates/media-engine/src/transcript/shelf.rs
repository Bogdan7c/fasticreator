//! Готовые тексты на диске: у каждого файла своя папка, у каждого участка свой JSON.
use super::{Listener, Section, Spoken, SpokenWord, VERSION};
use crate::{
    error::{EngineError, Result},
    fingerprint::SeenFile,
    time::{MediaRange, MediaTime},
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    ops::Range,
    path::PathBuf,
};

#[derive(Serialize, Deserialize)]
struct SpokenFile {
    start: i64,
    end: i64,
    text: String,
    language: String,
    is_doubtful: bool,
    /// Начало, конец и байты текста каждого слова. В старых файлах слов нет.
    #[serde(default)]
    words: Option<Vec<(i64, i64, Range<usize>)>>,
    /// Начало и конец каждой запинки. В старых файлах их нет.
    #[serde(default)]
    hums: Option<Vec<(i64, i64)>>,
}

/// Папка с текстами одного файла, услышанными одной моделью.
pub(super) struct TextFolder(PathBuf);

impl TextFolder {
    /// Тексты файла, каким его видели.
    pub(super) fn seen(file: &SeenFile, listener: &Listener) -> Self {
        let mut name = file.print();
        name.add(listener.model.as_bytes());
        name.add(&VERSION.to_le_bytes());
        Self(listener.shelf.join(name.name()))
    }

    /// Тексты того файла, что лежит на месте сейчас.
    #[cfg(test)]
    pub(super) fn of(source: &std::path::Path, listener: &Listener) -> Result<Self> {
        Ok(Self::seen(&SeenFile::of(source)?, listener))
    }

    pub(super) fn path(&self, section: Section) -> PathBuf {
        self.0.join(format!("{:06}.json", section.0))
    }

    /// `None`: этого участка ещё нет.
    pub(super) fn read(&self, section: Section) -> Option<Vec<Spoken>> {
        let path = self.path(section);
        let read = fs::read(&path)
            .and_then(|bytes| Ok(serde_json::from_slice::<Vec<SpokenFile>>(&bytes)?));
        match read {
            Ok(phrases) => {
                crate::used_mark::mark_as_used(&path);
                Some(phrases.into_iter().map(from_file).collect())
            }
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
        words: spoken.words.as_ref().map(|words| {
            let words = words.iter();
            words
                .map(|word| (word.start.ticks(), word.end.ticks(), word.text.clone()))
                .collect()
        }),
        hums: spoken.hums.as_ref().map(|hums| {
            let hums = hums.iter();
            hums.map(|hum| (hum.start.ticks(), hum.end.ticks()))
                .collect()
        }),
    }
}

fn from_file(file: SpokenFile) -> Spoken {
    // Испорченное место слова не должно уронить программу: такие слова найдут заново.
    let words = file.words.filter(|words| {
        words
            .iter()
            .all(|(_, _, text)| file.text.get(text.clone()).is_some())
    });
    Spoken {
        start: MediaTime::from_ticks(file.start),
        end: MediaTime::from_ticks(file.end),
        text: file.text,
        language: file.language,
        is_doubtful: file.is_doubtful,
        words: words.map(|words| {
            let word = |(start, end, text)| SpokenWord {
                start: MediaTime::from_ticks(start),
                end: MediaTime::from_ticks(end),
                text,
            };
            words.into_iter().map(word).collect()
        }),
        hums: file.hums.map(|hums| {
            let hum = |(start, end)| {
                MediaRange::new(MediaTime::from_ticks(start), MediaTime::from_ticks(end))
            };
            hums.into_iter().map(hum).collect()
        }),
    }
}
