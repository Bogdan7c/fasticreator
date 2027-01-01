//! Отслеженные предметы и привязки в файле проекта.
use super::numbers::Number;
use super::read::mark_of;
use super::{error::LoadError, schema::is_default};
use crate::model::{
    ids::{ClipId, MediaId, ObjectId},
    mask::MaskVector,
    time::Time,
    tracking::{
        Corners, FitKey, Follow, MotionPath, ObjectSpec, Outline, PathPoint, Pose, SurfaceFit,
        TrackedObject, Trust, WhenHidden,
    },
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackedObjectFile {
    pub id: Number,
    pub name: String,
    pub source: Number,
    /// Кадр, на котором предмет обвели.
    pub drawn_at_ticks: i64,
    /// Середина и стороны рамки в долях ширины картинки, поворот в градусах.
    pub outline: [f32; 5],
    /// Углы плоской поверхности, поставленные на разных кадрах. Нет — поверхность сама рамка.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<FitFile>,
    /// Кадры, которые человек поправил или проверил.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checked_ticks: Vec<i64>,
    /// Кадры через точку с запятой: момент, x, y, размер, поворот, уверенность, восемь чисел
    /// углов на поверхности и уверенность в наклоне. Обычным списком минута пути заняла бы в файле
    /// десять тысяч строк.
    pub path: String,
    /// Примета содержимого файла, по которому найден путь. В старых проектах её нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_from: Option<String>,
    /// Клип, на котором предмет показали: с версии 55.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_on: Option<Number>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FitFile {
    /// Кадр, на котором углы поставили первыми.
    pub main_ticks: i64,
    pub keys: Vec<FitKeyFile>,
}

/// Углы на одном кадре: x и y каждого в первом кадре предмета, по часовой стрелке от левого
/// верхнего.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FitKeyFile {
    pub at_ticks: i64,
    pub corners: [f32; 8],
}

/// Привязка клипа или маски.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FollowFile {
    pub object: Number,
    /// Где предмет был при привязке: x, y, размер, поворот.
    pub home: [f32; 4],
    /// Где тогда стояли углы его рамки.
    pub home_corners: [f32; 8],
    #[serde(default, skip_serializing_if = "is_default")]
    pub ignores_position: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub takes_size: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub takes_rotation: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub lies_on_surface: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub goes_behind: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub matches_footage: bool,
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
        id: object.id().into(),
        name: object.name().to_owned(),
        source: object.source().into(),
        drawn_at_ticks: object.drawn_at().ticks(),
        outline: [center.x, center.y, size.x, size.y, rotation],
        fit: object.surface().main().map(|main| FitFile {
            main_ticks: main.at.ticks(),
            keys: object.surface().keys().iter().map(key_file).collect(),
        }),
        checked_ticks: object.checked().iter().map(|at| at.ticks()).collect(),
        path: points.collect::<Vec<_>>().join(";"),
        made_from: object.made_from().map(|mark| mark.to_string()),
        shown_on: object.shown_on().map(Number::from),
    }
}

fn key_file(key: &FitKey) -> FitKeyFile {
    FitKeyFile {
        at_ticks: key.at.ticks(),
        corners: numbers_of(key.corners),
    }
}

/// `None` — такой поверхности не бывает.
fn fit_of(file: &FitFile) -> Option<SurfaceFit> {
    let keys = file.keys.iter().map(|key| {
        Some(FitKey {
            at: Time::from_ticks(key.at_ticks),
            corners: corners_of(key.corners)?,
        })
    });
    SurfaceFit::restored(
        keys.collect::<Option<_>>()?,
        Time::from_ticks(file.main_ticks),
    )
}

fn numbers_of(corners: Corners) -> [f32; 8] {
    let [a, b, c, d] = corners.0;
    [a.x, a.y, b.x, b.y, c.x, c.y, d.x, d.y]
}

/// `None` — такой плоской поверхности не бывает.
fn corners_of(numbers: [f32; 8]) -> Option<Corners> {
    let corner = |index: usize| MaskVector::new(numbers[index * 2], numbers[index * 2 + 1]);
    Corners(std::array::from_fn(corner)).sound()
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
    let corners = numbers_of(point.surface).map(|number| number.to_string());
    let corners = corners.join(" ");
    let tilt = if point.is_surface_sure { 's' } else { 'd' };
    let MaskVector { x, y } = place;
    format!("{ticks} {x} {y} {scale} {rotation} {trust} {corners} {tilt}")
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
    let checked: Vec<_> = file
        .checked_ticks
        .iter()
        .map(|ticks| Time::from_ticks(*ticks))
        .collect();
    if !outline.is_sound() || !checked.is_sorted() {
        return Err(broken());
    }
    let spec = ObjectSpec {
        name: file.name.clone(),
        source: MediaId::from(file.source),
        drawn_at: Time::from_ticks(file.drawn_at_ticks),
        outline,
        surface: match &file.fit {
            Some(fit) => fit_of(fit).ok_or_else(broken)?,
            None => SurfaceFit::default(),
        },
        checked,
        path: points.and_then(MotionPath::new).ok_or_else(broken)?,
        made_from: mark_of(file.made_from.as_deref()),
        shown_on: file.shown_on.map(ClipId::from),
    };
    Ok((ObjectId::from(file.id), spec))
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
    let mut corners = [0.0; 8];
    for number in &mut corners {
        *number = parts.next()?.parse().ok()?;
    }
    let is_surface_sure = match parts.next()? {
        "s" => true,
        "d" => false,
        _ => return None,
    };
    let is_whole = parts.next().is_none();
    is_whole.then_some(PathPoint {
        from,
        pose,
        surface: corners_of(corners)?,
        is_surface_sure,
        trust,
    })
}

pub(super) fn follow_file(follow: &Follow) -> FollowFile {
    let Pose {
        place,
        scale,
        rotation,
    } = follow.home;
    FollowFile {
        object: follow.object.into(),
        home: [place.x, place.y, scale, rotation],
        home_corners: numbers_of(follow.home_corners),
        ignores_position: !follow.position,
        takes_size: follow.size,
        takes_rotation: follow.rotation,
        lies_on_surface: follow.surface,
        goes_behind: follow.goes_behind,
        matches_footage: follow.matches_footage,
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
    let broken = || LoadError::BrokenFollow {
        object: file.object.get(),
    };
    if !home.is_sound() || !file.smoothing.is_finite() {
        return Err(broken());
    }
    Ok(Follow {
        object: ObjectId::from(file.object),
        home,
        home_corners: corners_of(file.home_corners).ok_or_else(broken)?,
        surface: file.lies_on_surface,
        goes_behind: file.goes_behind,
        matches_footage: file.matches_footage,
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
