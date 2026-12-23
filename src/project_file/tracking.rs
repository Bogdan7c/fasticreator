//! Отслеженные предметы и привязки в файле проекта.
use super::{error::LoadError, schema::is_default};
use crate::model::{
    ids::{MediaId, ObjectId},
    mask::MaskVector,
    time::Time,
    tracking::{
        Follow, MotionPath, ObjectSpec, Outline, PathPoint, Pose, TrackedObject, Trust, WhenHidden,
    },
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackedObjectFile {
    pub id: u64,
    pub name: String,
    pub source: u64,
    /// Кадр, на котором предмет обвели.
    pub drawn_at_ticks: i64,
    /// Середина и стороны рамки в долях ширины картинки, поворот в градусах.
    pub outline: [f32; 5],
    /// Кадры через точку с запятой: момент, x, y, размер, поворот, уверенность. Обычным списком
    /// минута пути заняла бы в файле десять тысяч строк.
    pub path: String,
}

/// Привязка клипа или маски.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FollowFile {
    pub object: u64,
    /// Где предмет был при привязке: x, y, размер, поворот.
    pub home: [f32; 4],
    #[serde(default, skip_serializing_if = "is_default")]
    pub ignores_position: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub takes_size: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub takes_rotation: bool,
    pub smoothing: f32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub when_hidden: WhenHiddenFile,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhenHiddenFile {
    #[default]
    Fade,
    Wait,
    Continue,
}

pub(super) fn object_file(object: &TrackedObject) -> TrackedObjectFile {
    let Outline {
        center,
        size,
        rotation,
    } = *object.outline();
    let points = object.path().points().iter().map(point_text);
    TrackedObjectFile {
        id: object.id().value(),
        name: object.name().to_owned(),
        source: object.source().value(),
        drawn_at_ticks: object.drawn_at().ticks(),
        outline: [center.x, center.y, size.x, size.y, rotation],
        path: points.collect::<Vec<_>>().join(";"),
    }
}

/// `f32` печатается кратчайшей записью, которая читается обратно тем же числом.
fn point_text(point: &PathPoint) -> String {
    let Pose {
        place,
        scale,
        rotation,
    } = point.pose;
    let trust = match point.trust {
        Trust::Sure => 's',
        Trust::Doubtful => 'd',
        Trust::Hidden => 'h',
    };
    let ticks = point.from.ticks();
    format!("{ticks} {} {} {scale} {rotation} {trust}", place.x, place.y)
}

pub(super) fn object_of(file: &TrackedObjectFile) -> Result<(ObjectId, ObjectSpec), LoadError> {
    let broken = || LoadError::BrokenTrackedObject {
        name: file.name.clone(),
    };
    let points: Option<Vec<_>> = file.path.split(';').map(point_of).collect();
    let [x, y, width, height, rotation] = file.outline;
    let outline = Outline {
        center: MaskVector::new(x, y),
        size: MaskVector::new(width, height),
        rotation,
    };
    if !outline.is_sound() {
        return Err(broken());
    }
    let spec = ObjectSpec {
        name: file.name.clone(),
        source: MediaId::from_value(file.source),
        drawn_at: Time::from_ticks(file.drawn_at_ticks),
        outline,
        path: points.and_then(MotionPath::new).ok_or_else(broken)?,
    };
    Ok((ObjectId::from_value(file.id), spec))
}

fn point_of(text: &str) -> Option<PathPoint> {
    let mut parts = text.split(' ');
    let from = Time::from_ticks(parts.next()?.parse().ok()?);
    let mut number = || parts.next()?.parse::<f32>().ok();
    let pose = Pose {
        place: MaskVector::new(number()?, number()?),
        scale: number()?,
        rotation: number()?,
    };
    let trust = match parts.next()? {
        "s" => Trust::Sure,
        "d" => Trust::Doubtful,
        "h" => Trust::Hidden,
        _ => return None,
    };
    let is_whole = parts.next().is_none();
    is_whole.then_some(PathPoint { from, pose, trust })
}

pub(super) fn follow_file(follow: &Follow) -> FollowFile {
    let Pose {
        place,
        scale,
        rotation,
    } = follow.home;
    FollowFile {
        object: follow.object.value(),
        home: [place.x, place.y, scale, rotation],
        ignores_position: !follow.position,
        takes_size: follow.size,
        takes_rotation: follow.rotation,
        smoothing: follow.smoothing,
        when_hidden: match follow.when_hidden {
            WhenHidden::Fade => WhenHiddenFile::Fade,
            WhenHidden::Wait => WhenHiddenFile::Wait,
            WhenHidden::Continue => WhenHiddenFile::Continue,
        },
    }
}

pub(super) fn follow_of(file: &FollowFile) -> Result<Follow, LoadError> {
    let [x, y, scale, rotation] = file.home;
    let home = Pose {
        place: MaskVector::new(x, y),
        scale,
        rotation,
    };
    if !home.is_sound() || !file.smoothing.is_finite() {
        return Err(LoadError::BrokenFollow {
            object: file.object,
        });
    }
    Ok(Follow {
        object: ObjectId::from_value(file.object),
        home,
        position: !file.ignores_position,
        size: file.takes_size,
        rotation: file.takes_rotation,
        smoothing: file.smoothing.clamp(0.0, 100.0),
        when_hidden: match file.when_hidden {
            WhenHiddenFile::Fade => WhenHidden::Fade,
            WhenHiddenFile::Wait => WhenHidden::Wait,
            WhenHiddenFile::Continue => WhenHidden::Continue,
        },
    })
}
