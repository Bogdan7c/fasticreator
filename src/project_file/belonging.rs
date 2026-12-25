//! Кому принадлежит клип.
use super::{LoadError, text::finite};
use crate::model::{
    belonging::{Belonging, Stance},
    ids::ClipId,
    mask::MaskVector,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BelongingFile {
    /// Номера кусков родителя.
    pub pieces: Vec<u64>,
    /// Как родитель стоял, когда клип привязали: середина, размер осей в долях, поворот.
    pub home: [f32; 5],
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
