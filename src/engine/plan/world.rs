//! Мир физики одного монтажа: кто в нём падает, кто мешает и что их толкает.
//!
//! Снимок монтажа только собирает участников. Считает их тот, кому [`WorldMaker`] отдал этот список, а клипы потом
//! спрашивают у него своё место.
use super::track::PlaybackClip;
use crate::{
    engine::clip_area::resting_area,
    model::{
        physics::{Bodies, BodyBoard, PhysicsRole},
        project::{LaidArea, MontageView, Project},
        settings::FrameSize,
    },
};
use std::sync::Arc;

/// Считает миры. Отвечает сразу: сам расчёт идёт отдельно.
pub trait WorldMaker: Send + Sync {
    fn bodies_of(&self, world: World) -> Arc<dyn Bodies>;
}

/// Участники и кадр. Одинаковые миры дают одинаковые падения.
#[derive(Debug, Clone, PartialEq)]
pub struct World {
    pub(in crate::engine) frame: FrameSize,
    /// Тела: по дорожкам, а на дорожке — по времени.
    pub(in crate::engine) members: Vec<Member>,
    pub(in crate::engine) forces: Vec<PlaybackClip>,
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::engine) struct Member {
    pub(in crate::engine) clip: PlaybackClip,
    /// Рамка картинки от середины клипа: ею сталкивается то, у чего нет собственного края.
    pub(in crate::engine) area: Option<LaidArea>,
}

impl World {
    /// `None` — в этом монтаже никто не падает, и считать нечего.
    pub(super) fn of(project: &Project, montage: &MontageView) -> Option<Self> {
        let mut clips = montage.clips();
        if !clips.any(|clip| clip.enabled() && clip.released_at().is_some()) {
            return None;
        }
        // Место участников считается без физики: её ответ от него и зависит.
        let project = project.with_bodies(BodyBoard::default());
        let tracks = montage.tracks();
        let mut world = Self {
            frame: project.frame_of(tracks),
            members: Vec::new(),
            forces: Vec::new(),
        };
        for track in tracks.iter().filter(|track| track.visible()) {
            for clip in track.clips().iter().filter(|clip| clip.enabled()) {
                let Some(physics) = clip.physics() else {
                    continue;
                };
                let own = PlaybackClip::alone(&project, track, tracks, clip);
                match physics.role() {
                    PhysicsRole::Force(_) => world.forces.push(own),
                    PhysicsRole::Solid | PhysicsRole::Obstacle if own.body_pieces().is_some() => {
                        let area = resting_area(&project, clip, clip.start());
                        world.members.push(Member { clip: own, area });
                    }
                    PhysicsRole::Solid | PhysicsRole::Obstacle => {}
                }
            }
        }
        Some(world)
    }
}
