//! Прибавленные детали в файле проекта.
use crate::model::detail::{DetailCare, DetailQuality, DetailSize};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailSizeFile {
    Same,
    #[default]
    Double,
    Quadruple,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailQualityFile {
    #[default]
    Fast,
    Best,
}

/// Чего в записи нет, то обычное.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetailCareFile {
    pub strength: u8,
    pub size: DetailSizeFile,
    pub quality: DetailQualityFile,
}

impl From<DetailCare> for DetailCareFile {
    fn from(care: DetailCare) -> Self {
        Self {
            strength: care.strength,
            size: match care.size {
                DetailSize::Same => DetailSizeFile::Same,
                DetailSize::Double => DetailSizeFile::Double,
                DetailSize::Quadruple => DetailSizeFile::Quadruple,
            },
            quality: match care.quality {
                DetailQuality::Fast => DetailQualityFile::Fast,
                DetailQuality::Best => DetailQualityFile::Best,
            },
        }
    }
}

impl From<DetailCareFile> for DetailCare {
    fn from(file: DetailCareFile) -> Self {
        Self {
            strength: file.strength.min(100),
            size: match file.size {
                DetailSizeFile::Same => DetailSize::Same,
                DetailSizeFile::Double => DetailSize::Double,
                DetailSizeFile::Quadruple => DetailSize::Quadruple,
            },
            quality: match file.quality {
                DetailQualityFile::Fast => DetailQuality::Fast,
                DetailQualityFile::Best => DetailQuality::Best,
            },
        }
    }
}
