//! Стабилизация клипа в файле проекта. Сами замеры сюда не попадают: они посчитаются заново.
use super::numbers::Number;
use crate::model::{
    ids::ObjectId,
    steadiness::{EdgeCover, Steadiness, SteadyMode},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteadinessFile {
    pub mode: SteadyModeFile,
    /// Плавность и наибольшее приближение, в процентах.
    pub strength: f32,
    pub most_zoom: f32,
    pub edges: EdgeCoverFile,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeCoverFile {
    Neighbors,
    Zoom,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SteadyModeFile {
    Smooth,
    Tripod,
    Object { object: Number },
}

pub(super) fn steadiness_file(steadiness: &Steadiness) -> SteadinessFile {
    SteadinessFile {
        mode: match steadiness.mode() {
            SteadyMode::Smooth => SteadyModeFile::Smooth,
            SteadyMode::Tripod => SteadyModeFile::Tripod,
            SteadyMode::Object(object) => SteadyModeFile::Object {
                object: object.into(),
            },
        },
        strength: steadiness.strength(),
        most_zoom: steadiness.most_zoom(),
        edges: match steadiness.edges() {
            EdgeCover::Neighbors => EdgeCoverFile::Neighbors,
            EdgeCover::Zoom => EdgeCoverFile::Zoom,
        },
    }
}

/// Числа за пределами встают на ближайший край: испорченная ручка не повод не открыть проект.
pub(super) fn steadiness_of(file: &SteadinessFile) -> Steadiness {
    let mode = match file.mode {
        SteadyModeFile::Smooth => SteadyMode::Smooth,
        SteadyModeFile::Tripod => SteadyMode::Tripod,
        SteadyModeFile::Object { object } => SteadyMode::Object(ObjectId::from(object)),
    };
    Steadiness::default()
        .with_mode(mode)
        .with_strength(file.strength)
        .with_most_zoom(file.most_zoom)
        .with_edges(match file.edges {
            EdgeCoverFile::Neighbors => EdgeCover::Neighbors,
            EdgeCoverFile::Zoom => EdgeCover::Zoom,
        })
}
