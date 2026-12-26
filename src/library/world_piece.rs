//! Плитки раздела Forces: то, что толкает падающее, и то, обо что оно стукается.
use crate::model::{
    clip_style::ClipStyle,
    physics::{ForceKind, Physics, PhysicsRole},
    project::ClipSpec,
    settings::FrameSize,
    shape::{Shape, ShapeKind, ShapeKnob},
    time::TimeRange,
};
use property::KnobValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorldPiece {
    Force(ForceKind),
    Ground,
    Wall,
}

/// Толщина земли и стены, доля высоты кадра.
const THICKNESS: f32 = 0.08;
/// Какую часть высоты кадра занимает стена и где она стоит, в долях ширины от середины.
const WALL_HEIGHT: f32 = 0.6;
const WALL_PLACE: f32 = 0.35;

impl WorldPiece {
    pub const ALL: [Self; 7] = [
        Self::Force(ForceKind::Gravity),
        Self::Force(ForceKind::Wind),
        Self::Force(ForceKind::Vortex),
        Self::Force(ForceKind::Push),
        Self::Force(ForceKind::Pull),
        Self::Ground,
        Self::Wall,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Force(force) => force.label(),
            Self::Ground => "Ground",
            Self::Wall => "Wall",
        }
    }

    /// Клип, который встанет на таймлайн. Земля и стена — обычные фигуры, которые уже умеют мешать: их тянут, красят
    /// и гнут, как любую другую.
    pub fn spec(self, frame: FrameSize, range: TimeRange) -> ClipSpec {
        let (width, height) = (frame.width() as f32, frame.height() as f32);
        let thick = height * THICKNESS;
        let (sides, place) = match self {
            Self::Force(force) => return ClipSpec::force(force, range),
            Self::Ground => ([width, thick], [0.0, (height - thick) / 2.0]),
            Self::Wall => (
                [thick, height * WALL_HEIGHT],
                [width * WALL_PLACE, height * (1.0 - WALL_HEIGHT) / 2.0],
            ),
        };
        let mut shape = Shape::fitting(ShapeKind::Rectangle, frame);
        for (knob, side) in ShapeKnob::SIZE.into_iter().zip(sides) {
            shape.set_constant(knob.id(), &KnobValue::Number(side));
        }
        let mut style = ClipStyle::default();
        [style.pos_x, style.pos_y] = place;
        ClipSpec::shape(shape, range)
            .named(self.label())
            .with_style(style)
            .with_physics(Physics::new(PhysicsRole::Obstacle))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::model::{
        project::{Project, TrackKind},
        settings::ProjectSettings,
        time::Time,
    };

    /// Каждая плитка встаёт на дорожку уже рабочей: силы толкают, земля и стена мешают.
    #[test]
    fn every_piece_works_as_soon_as_it_is_placed() {
        let frame = ProjectSettings::default().frame_size();
        let range = TimeRange::new(Time::ZERO, Time::from_ticks(1_000_000)).unwrap();
        for piece in WorldPiece::ALL {
            let mut project = Project::new(ProjectSettings::default());
            let track = project.add_track(TrackKind::Text, "T");
            let clip = project.add_clip(track, piece.spec(frame, range)).unwrap();
            let clip = project.clip(clip).unwrap();
            assert_eq!(clip.name(), piece.label());
            let role = clip.physics().unwrap().role();
            match piece {
                WorldPiece::Force(force) => {
                    assert!(clip.is_force());
                    assert_eq!(role, PhysicsRole::Force(force));
                }
                WorldPiece::Ground | WorldPiece::Wall => {
                    assert_eq!(role, PhysicsRole::Obstacle);
                    assert!(clip.body_pieces().is_some());
                }
            }
        }
    }
}
