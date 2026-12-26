//! Плитки физики: вода и песок, то, что толкает падающее, то, обо что оно стукается, и то, чем его привязывают.
use crate::model::{
    clip_style::ClipStyle,
    mask::MaskVector,
    physics::{ForceKind, Grip, JointKind, LinkKind, MatterKind, Physics, PhysicsRole},
    project::ClipSpec,
    settings::FrameSize,
    shape::{LineEnd, Shape, ShapeKind, ShapeKnob},
    time::TimeRange,
};
use property::KnobValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorldPiece {
    Matter(MatterKind),
    Force(ForceKind),
    Ground,
    Wall,
    Link(LinkKind),
    Joint(JointKind),
}

/// Предмет, к которому сразу привязывают связь.
#[derive(Debug, Clone, PartialEq)]
pub struct Tied {
    pub grip: Grip,
    /// Верх и середина предмета в кадре.
    pub top: MaskVector,
    pub middle: MaskVector,
}

/// Толщина земли и стены, доля высоты кадра.
const THICKNESS: f32 = 0.08;
/// Какую часть высоты кадра занимает стена и где она стоит, в долях ширины от середины.
const WALL_HEIGHT: f32 = 0.6;
const WALL_PLACE: f32 = 0.35;
/// Длина новой верёвки и пружины и провис, доли высоты кадра.
const LINK_LENGTH: f32 = 0.32;
const SAG: f32 = 0.18;
/// Как высоко над серединой стоит новый источник, доля высоты кадра: струю видно сразу и ей есть куда литься.
const SOURCE_HEIGHT: f32 = 0.38;
/// Как низко под серединой стоит источник дыма и огня.
const SOURCE_DEPTH: f32 = 0.34;

impl WorldPiece {
    pub const MATTER: [Self; 8] = [
        Self::Matter(MatterKind::Smoke),
        Self::Matter(MatterKind::Fire),
        Self::Matter(MatterKind::Water),
        Self::Matter(MatterKind::Sand),
        Self::Matter(MatterKind::Snow),
        Self::Matter(MatterKind::Honey),
        Self::Matter(MatterKind::Jelly),
        Self::Matter(MatterKind::Clay),
    ];

    pub const FORCES: [Self; 7] = [
        Self::Force(ForceKind::Gravity),
        Self::Force(ForceKind::Wind),
        Self::Force(ForceKind::Vortex),
        Self::Force(ForceKind::Push),
        Self::Force(ForceKind::Pull),
        Self::Ground,
        Self::Wall,
    ];

    pub const CONNECT: [Self; 4] = [
        Self::Link(LinkKind::Rope),
        Self::Link(LinkKind::Spring),
        Self::Joint(JointKind::Hinge),
        Self::Joint(JointKind::Motor),
    ];

    /// Привязывают ли этим что-нибудь.
    pub const fn connects(self) -> bool {
        matches!(self, Self::Link(_) | Self::Joint(_))
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Matter(matter) => matter.label(),
            Self::Force(force) => force.label(),
            Self::Link(link) => link.label(),
            Self::Joint(joint) => joint.label(),
            Self::Ground => "Ground",
            Self::Wall => "Wall",
        }
    }

    /// Клип, который встанет на таймлайн. `tied` — предмет, который связь сразу держит. Земля и стена — обычные фигуры, которые уже умеют мешать: их тянут, красят
    /// и гнут, как любую другую.
    pub fn spec(self, frame: FrameSize, range: TimeRange, tied: Option<Tied>) -> ClipSpec {
        let (width, height) = (frame.width() as f32, frame.height() as f32);
        let thick = height * THICKNESS;
        let (sides, place) = match self {
            Self::Matter(matter) => {
                // Воде нужно место внизу, а дыму — наверху.
                let place = if matter.is_gas() {
                    SOURCE_DEPTH
                } else {
                    -SOURCE_HEIGHT
                };
                let style = ClipStyle {
                    pos_y: height * place,
                    ..ClipStyle::default()
                };
                return ClipSpec::matter(matter, frame, range).with_style(style);
            }
            Self::Force(force) => return ClipSpec::force(force, range),
            Self::Link(link) => return linked(link, (frame, range), tied),
            Self::Joint(joint) => return joined(joint, range, tied),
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

/// Верёвка или пружина. Без предмета она висит посреди кадра, с предметом — держит его сверху.
fn linked(link: LinkKind, (frame, range): (FrameSize, TimeRange), tied: Option<Tied>) -> ClipSpec {
    let height = frame.height() as f32;
    let long = height * LINK_LENGTH;
    let mut physics = Physics::new(PhysicsRole::Link(link));
    let (from, to, bend) = match (link, &tied) {
        (_, Some(tied)) => (tied.top.minus(MaskVector::new(0.0, long)), tied.top, 0.0),
        (LinkKind::Rope, None) => (
            MaskVector::new(-long, -long / 2.0),
            MaskVector::new(long, -long / 2.0),
            height * SAG,
        ),
        (LinkKind::Spring, None) => (
            MaskVector::new(0.0, -long / 2.0),
            MaskVector::new(0.0, long / 2.0),
            0.0,
        ),
    };
    if let Some(tied) = tied {
        physics.set_grip(LineEnd::Finish as usize, Some(tied.grip));
    }
    let mut shape = Shape::between(ShapeKind::Line, frame, from, to);
    let bend = MaskVector::new(0.0, bend);
    shape.set_constant(ShapeKnob::Bend.id(), &bend.into());
    ClipSpec::shape(shape, range)
        .named(link.label())
        .with_physics(physics)
}

/// Шарнир или мотор. Скрепляет он то, что под ним: шарнир ставят на верх предмета, мотор — в середину.
fn joined(joint: JointKind, range: TimeRange, tied: Option<Tied>) -> ClipSpec {
    let place = tied.map_or(MaskVector::ZERO, |tied| match joint {
        JointKind::Hinge => tied.top,
        JointKind::Motor => tied.middle,
    });
    let mut style = ClipStyle::default();
    [style.pos_x, style.pos_y] = [place.x, place.y];
    ClipSpec::joint(joint, range).with_style(style)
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
        let all = WorldPiece::FORCES.into_iter().chain(WorldPiece::CONNECT);
        let all = all.chain(WorldPiece::MATTER);
        for piece in all {
            let mut project = Project::new(ProjectSettings::default());
            let track = project.add_track(TrackKind::Text, "T");
            let clip = project
                .add_clip(track, piece.spec(frame, range, None))
                .unwrap();
            let clip = project.clip(clip).unwrap();
            assert_eq!(clip.name(), piece.label());
            let role = clip.physics().unwrap().role();
            match piece {
                WorldPiece::Matter(matter) => {
                    assert!(clip.is_matter());
                    assert_eq!(role, PhysicsRole::Matter(matter));
                }
                WorldPiece::Force(force) => {
                    assert!(clip.is_force());
                    assert_eq!(role, PhysicsRole::Force(force));
                }
                WorldPiece::Link(link) => assert_eq!(clip.tether(), Some(link)),
                WorldPiece::Joint(joint) => assert_eq!(clip.joint(), Some(joint)),
                WorldPiece::Ground | WorldPiece::Wall => {
                    assert_eq!(role, PhysicsRole::Obstacle);
                    assert!(clip.body_pieces().is_some());
                }
            }
        }
    }
}
