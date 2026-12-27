//! Числовые ручки движений. Описания — `knobs/motion.toml`.
use super::{MotionKind, TextUnit, seconds_of};
use crate::model::knobs::{self, Number};

/// Порядок — порядок показа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MotionParameter {
    Length,
    Bounce,
    Overlap,
    FromX,
    FromY,
    FromScale,
    FromAngle,
    FromBlur,
    FromOpacity,
    FromDrawn,
    FillFrom,
    Pen,
    Strength,
    Period,
    Crossing,
    SpeedX,
    SpeedY,
    Zoom,
    Turn,
}

impl MotionParameter {
    pub const ALL: [Self; 19] = [
        Self::Length,
        Self::Bounce,
        Self::Overlap,
        Self::FromX,
        Self::FromY,
        Self::FromScale,
        Self::FromAngle,
        Self::FromBlur,
        Self::FromOpacity,
        Self::FromDrawn,
        Self::FillFrom,
        Self::Pen,
        Self::Strength,
        Self::Period,
        Self::Crossing,
        Self::SpeedX,
        Self::SpeedY,
        Self::Zoom,
        Self::Turn,
    ];

    pub fn described(self) -> &'static Number {
        &knobs::MOTION[self as usize]
    }

    /// Значение ручки. `None` — у этого движения её нет.
    pub fn read(self, kind: &MotionKind) -> Option<f32> {
        if self == Self::Length {
            return kind.length().map(|length| length.as_secs_f64() as f32);
        }
        match kind {
            MotionKind::Move { movement, .. } => match self {
                Self::Bounce => movement.bounce(),
                Self::Overlap => Some(movement.overlap),
                Self::FromX => Some(movement.pose.x),
                Self::FromY => Some(movement.pose.y),
                Self::FromScale => Some(movement.pose.scale),
                Self::FromAngle => Some(movement.pose.rotation),
                Self::FromBlur => Some(movement.pose.blur),
                Self::FromOpacity => Some(movement.pose.opacity),
                Self::FromDrawn => Some(movement.pose.drawn),
                Self::FillFrom => movement.draws().then_some(movement.draw.fill_from),
                Self::Pen => movement.draws().then_some(movement.draw.pen),
                _ => None,
            },
            MotionKind::Cycle(cycle) => match self {
                Self::Strength => Some(cycle.strength),
                Self::Period => Some(cycle.period.as_secs_f64() as f32),
                Self::Crossing => {
                    (cycle.unit == TextUnit::Copy).then(|| cycle.crossing.as_secs_f64() as f32)
                }
                _ => None,
            },
            MotionKind::Travel(travel) => match self {
                Self::SpeedX => Some(travel.x),
                Self::SpeedY => Some(travel.y),
                Self::Zoom => Some(travel.zoom),
                Self::Turn => Some(travel.turn),
                _ => None,
            },
            MotionKind::Join { .. } => None,
        }
    }

    /// Ставит значение, прижатое к пределам. Чужую ручку движение не замечает.
    pub fn write(self, kind: &mut MotionKind, value: f32) {
        let value = self.described().limits().clamp(value);
        let time = seconds_of(f64::from(value));
        if self == Self::Length {
            *kind = kind.clone().with_length(time);
            return;
        }
        if self.read(kind).is_none() {
            return;
        }
        let place = match kind {
            MotionKind::Move { movement, .. } => match self {
                Self::Bounce => return movement.set_bounce(value),
                Self::Overlap => &mut movement.overlap,
                Self::FromX => &mut movement.pose.x,
                Self::FromY => &mut movement.pose.y,
                Self::FromScale => &mut movement.pose.scale,
                Self::FromAngle => &mut movement.pose.rotation,
                Self::FromBlur => &mut movement.pose.blur,
                Self::FromOpacity => &mut movement.pose.opacity,
                Self::FromDrawn => &mut movement.pose.drawn,
                Self::FillFrom => &mut movement.draw.fill_from,
                Self::Pen => &mut movement.draw.pen,
                _ => return,
            },
            MotionKind::Cycle(cycle) => match self {
                Self::Strength => &mut cycle.strength,
                Self::Period => {
                    cycle.period = time;
                    return;
                }
                Self::Crossing => {
                    cycle.crossing = time;
                    return;
                }
                _ => return,
            },
            MotionKind::Travel(travel) => match self {
                Self::SpeedX => &mut travel.x,
                Self::SpeedY => &mut travel.y,
                Self::Zoom => &mut travel.zoom,
                Self::Turn => &mut travel.turn,
                _ => return,
            },
            MotionKind::Join { .. } => return,
        };
        *place = value;
    }
}
