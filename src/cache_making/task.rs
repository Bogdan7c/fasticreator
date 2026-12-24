//! Задание помощнику.
use color::Profile;
use media_engine::{films::FilmQuality, steady::EdgePart};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum CacheTask {
    /// Края кадров одного куска файла.
    Edges(EdgesTask),
    /// Замеры и накидки для всего монтажа. `project` — он сам в формате файла проекта.
    Montage { project: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct EdgesTask {
    source: PathBuf,
    profile: Option<String>,
    number: u32,
    quality: QualityName,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum QualityName {
    Compact,
    Balanced,
    High,
}

impl CacheTask {
    pub(crate) fn edges(part: &EdgePart, quality: FilmQuality) -> Self {
        Self::Edges(EdgesTask {
            source: part.source.clone(),
            profile: part.profile.map(|profile| profile.key().to_owned()),
            number: part.number,
            quality: match quality {
                FilmQuality::Compact => QualityName::Compact,
                FilmQuality::Balanced => QualityName::Balanced,
                FilmQuality::High => QualityName::High,
            },
        })
    }
}

impl EdgesTask {
    pub(super) fn part(&self) -> Result<EdgePart, String> {
        let profile = self.profile.as_deref().map(|key| {
            Profile::from_key(key).ok_or_else(|| format!("Unknown color profile {key}"))
        });
        Ok(EdgePart {
            source: self.source.clone(),
            profile: profile.transpose()?,
            number: self.number,
        })
    }

    pub(super) const fn quality(&self) -> FilmQuality {
        match self.quality {
            QualityName::Compact => FilmQuality::Compact,
            QualityName::Balanced => FilmQuality::Balanced,
            QualityName::High => FilmQuality::High,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_comes_back_from_the_task_as_it_was() {
        let part = EdgePart {
            source: "/clips/a b.mov".into(),
            profile: Some(Profile::SLog3),
            number: 7,
        };
        let text = serde_json::to_string(&CacheTask::edges(&part, FilmQuality::High)).unwrap();
        let CacheTask::Edges(task) = serde_json::from_str(&text).unwrap() else {
            panic!("{text}");
        };
        assert_eq!(task.part(), Ok(part));
        assert_eq!(task.quality(), FilmQuality::High);
    }
}
