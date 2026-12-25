//! Кому принадлежит клип.
use super::{LoadError, schema::is_default, text::finite};
use crate::model::{
    belonging::{Belonging, Stance},
    ids::ClipId,
    mask::MaskVector,
    matte::{Matte, MatteReading},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BelongingFile {
    /// Номера кусков родителя.
    pub pieces: Vec<u64>,
    /// Как родитель стоял, когда клип привязали: середина, размер осей в долях, поворот.
    pub home: [f32; 5],
}

/// Чьей картинкой клип вырезан.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatteFile {
    pub pieces: Vec<u64>,
    /// `shape` или `brightness`.
    pub reading: MatteReadingFile,
    #[serde(default, skip_serializing_if = "is_default")]
    pub inverted: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub shows_source: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatteReadingFile {
    Shape,
    Brightness,
}

pub(super) fn matte_file(matte: &Matte) -> MatteFile {
    MatteFile {
        pieces: matte.pieces.iter().map(|piece| piece.value()).collect(),
        reading: match matte.reading {
            MatteReading::Shape => MatteReadingFile::Shape,
            MatteReading::Brightness => MatteReadingFile::Brightness,
        },
        inverted: matte.is_inverted,
        shows_source: matte.shows_source,
    }
}

pub(super) fn matte_of(file: &MatteFile) -> Matte {
    Matte {
        pieces: file
            .pieces
            .iter()
            .copied()
            .map(ClipId::from_value)
            .collect(),
        reading: match file.reading {
            MatteReadingFile::Shape => MatteReading::Shape,
            MatteReadingFile::Brightness => MatteReading::Brightness,
        },
        is_inverted: file.inverted,
        shows_source: file.shows_source,
    }
}

pub(super) fn belonging_file(own: &Belonging) -> BelongingFile {
    let Stance {
        middle,
        scale: [across, down],
        rotation,
    } = own.home;
    BelongingFile {
        pieces: own.pieces.iter().map(|piece| piece.value()).collect(),
        home: [middle.x, middle.y, across, down, rotation],
    }
}

pub(super) fn belonging_of(file: &BelongingFile) -> Result<Belonging, LoadError> {
    let [x, y, across, down, rotation] = file.home;
    Ok(Belonging {
        pieces: file
            .pieces
            .iter()
            .copied()
            .map(ClipId::from_value)
            .collect(),
        home: Stance {
            middle: MaskVector::new(finite(x)?, finite(y)?),
            scale: [finite(across)?, finite(down)?],
            rotation: finite(rotation)?,
        },
    })
}

pub(super) fn numbers_file(clips: &[Vec<ClipId>]) -> Vec<Vec<u64>> {
    let pieces = clips.iter();
    pieces
        .map(|pieces| pieces.iter().map(|piece| piece.value()).collect())
        .collect()
}

pub(super) fn numbers_of(file: &[Vec<u64>]) -> Vec<Vec<ClipId>> {
    let pieces = file.iter();
    pieces
        .map(|pieces| pieces.iter().copied().map(ClipId::from_value).collect())
        .collect()
}
