//! Гибкий клип на языке движка: сетки узелков из физики.
use crate::{
    engine::{plan::track::PlaybackClip, to_project_time},
    model::physics::{LimpPiece, PhysicsKnob},
};
use media_engine::timeline::{KnotMesh, LimpLook, LimpSource, Moment};
use std::sync::Arc;

/// Клип, который гнётся целиком: ткань, мягкая картинка или фигура.
#[derive(Debug)]
struct LimpClip(PlaybackClip);

/// `None` — клип твёрдый или гнёт свои буквы сам, внутри титра.
pub(super) fn source_of(clip: &PlaybackClip) -> Option<Arc<dyn LimpSource>> {
    let bends_whole = clip.is_limp() && !clip.falls_apart();
    bends_whole.then(|| Arc::new(LimpClip(clip.clone())) as Arc<dyn LimpSource>)
}

pub(in crate::engine) fn mesh_of(piece: LimpPiece) -> KnotMesh {
    KnotMesh {
        columns: piece.columns,
        window: piece.window.map(|corner| [corner.x, corner.y]),
        places: piece.places,
        torn: piece.torn,
    }
}

impl LimpSource for LimpClip {
    fn limp_at(&self, at: Moment<'_>) -> Option<LimpLook> {
        let clip = self.0.worn_at(at);
        let moment = to_project_time(at.at);
        let limp = clip.limp_at(moment)?;
        let shading = clip.physics().map_or(0.0, |physics| {
            physics.number_at(PhysicsKnob::Shading, clip.local_time(moment))
        });
        let is_cloth = clip.is_cloth();
        Some(LimpLook {
            pieces: limp.pieces.into_iter().map(mesh_of).collect(),
            // У мягкого складок нет: оно мнётся в плоскости кадра.
            shading: if is_cloth { shading / 100.0 } else { 0.0 },
        })
    }
}
