//! Отслеженные предметы, их путь и привязки к ним.
use super::{
    Around, Suggested, Wire,
    amounts::{Degrees, Percent, Plain, Point, SharePoint},
    field,
    ids::{ClipRef, MaskRef, MediaRef, ObjectRef},
    is_default,
    leads::{is_on, on},
    masks::whole_percent,
    mirror,
    time::SourceMoment,
};
use crate::{fault::Fault, reasons};
use document::model::tracking::{
    Corners as ModelCorners, FitKey as ModelFitKey, Follow as ModelFollow, MotionPath,
    ObjectSpec as ModelSpec, Outline as ModelOutline, PathPoint as ModelPathPoint,
    Pose as ModelPose, SurfaceFit as ModelFit, Trust,
};
use protocol::RefusalCode;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mirror! {
    /// Конец линии.
    enum LineEnd = document::model::shape::LineEnd { Start, Finish }
}

mirror! {
    /// Что привязывают к предмету.
    enum Follower = document::model::project::Follower {
        Clip(clip: ClipRef),
        Mask { clip: ClipRef, mask: MaskRef },
        /// Конец линии: остальная её часть стоит, где стояла.
        LineEnd { clip: ClipRef, end: LineEnd },
        /// Кадр самого клипа: стабилизация держит предмет на месте.
        Frame(clip: ClipRef),
    }
}

mirror! {
    /// Что делать, пока предмета не видно.
    #[derive(Copy, Default)]
    enum WhenHidden = document::model::tracking::WhenHidden {
        /// Плавно исчезнуть и появиться вместе с ним.
        #[default]
        Fade,
        /// Ждать там, где предмет видели последний раз.
        Wait,
        /// Плыть дальше по догадке.
        Continue,
    }
}

mirror! {
    /// Как лечь на поверхность.
    enum Laying = document::model::project::Laying {
        /// Целиком внутрь, с прежними пропорциями.
        Inside,
        /// Ровно по четырём углам: пропорции берутся у поверхности.
        Fill,
    }
}

/// Место, размер и поворот. Мера зависит от того, чьё это положение: доля ширины картинки у предмета, точки у клипа.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectPose {
    pub place: Point<Plain>,
    /// Во сколько раз; больше нуля.
    pub scale: Plain,
    pub rotation: Degrees,
}

impl Wire for ObjectPose {
    type Model = ModelPose;

    fn read(self, around: &Around<'_>) -> Result<ModelPose, Fault> {
        let pose = ModelPose {
            place: field!(around, self.place, "place"),
            scale: field!(around, self.scale, "scale"),
            rotation: field!(around, self.rotation, "rotation"),
        };
        if !pose.is_sound() {
            // Числа конечны: негодным бывает только размер.
            let wrong = Fault::with_code(RefusalCode::OutOfRange, reasons::VALUE_OUT_OF_RANGE);
            return Err(wrong.with("above", 0.0).inside("scale"));
        }
        Ok(pose)
    }

    fn write(model: &ModelPose) -> Self {
        let ModelPose {
            place,
            scale,
            rotation,
        } = model;
        Self {
            place: Wire::write(place),
            scale: Wire::write(scale),
            rotation: Wire::write(rotation),
        }
    }
}

/// Четыре угла по часовой стрелке от левого верхнего.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Corners(pub [Point<Plain>; 4]);

impl Wire for Corners {
    type Model = ModelCorners;

    fn read(self, around: &Around<'_>) -> Result<ModelCorners, Fault> {
        let corners = ModelCorners(self.0.read(around)?);
        corners.sound().ok_or_else(|| Fault::unreadable("corners"))
    }

    fn write(model: &ModelCorners) -> Self {
        Self(Wire::write(&model.0))
    }
}

/// Привязка к предмету. Свои место, размер и поворот привязанного остаются его ручками, а движение предмета
/// прибавляется к ним.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Follow {
    pub object: ObjectRef,
    /// Где предмет был в момент привязки: тогда привязанное стояло ровно по своим ручкам.
    /// Не названо — программа найдёт его сама в момент, который назвала команда.
    #[serde(default, skip_serializing_if = "Suggested::is_unnamed")]
    pub home: Suggested<ObjectPose>,
    /// Где тогда стояли углы его рамки.
    #[serde(default, skip_serializing_if = "Suggested::is_unnamed")]
    pub home_corners: Suggested<Corners>,
    #[serde(default = "on", skip_serializing_if = "is_on")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub position: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub size: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub rotation: bool,
    /// Лежит на поверхности предмета: место, размер, поворот и наклон берутся у неё вместе.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub surface: bool,
    /// Прохожий перед поверхностью закрывает и то, что на ней лежит.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub goes_behind: bool,
    /// Привязанное выглядит снятым вместе с поверхностью.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub matches_footage: bool,
    /// Сглаживание пути.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub smoothing: Percent,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub when_hidden: WhenHidden,
}

impl Wire for Follow {
    type Model = ModelFollow;

    fn read(self, around: &Around<'_>) -> Result<ModelFollow, Fault> {
        let smoothing = whole_percent(self.smoothing, around);
        Ok(ModelFollow {
            object: field!(around, self.object, "object"),
            home: field!(around, self.home, "home"),
            home_corners: field!(around, self.home_corners, "home_corners"),
            position: self.position,
            size: self.size,
            rotation: self.rotation,
            surface: self.surface,
            goes_behind: self.goes_behind,
            matches_footage: self.matches_footage,
            smoothing: smoothing.map_err(|fault| fault.inside("smoothing"))?,
            when_hidden: self.when_hidden.read(around)?,
        })
    }

    fn write(model: &ModelFollow) -> Self {
        let ModelFollow {
            object,
            home,
            home_corners,
            position,
            size,
            rotation,
            surface,
            goes_behind,
            matches_footage,
            smoothing,
            when_hidden,
        } = model;
        Self {
            object: Wire::write(object),
            home: Wire::write(home),
            home_corners: Wire::write(home_corners),
            position: *position,
            size: *size,
            rotation: *rotation,
            surface: *surface,
            goes_behind: *goes_behind,
            matches_footage: *matches_footage,
            smoothing: Wire::write(smoothing),
            when_hidden: Wire::write(when_hidden),
        }
    }
}

mirror! {
    /// Рамка предмета в кадре, на котором его обвели.
    struct Outline = ModelOutline {
        /// В долях ширины картинки.
        center: SharePoint,
        /// В долях ширины картинки.
        size: SharePoint,
        rotation: Degrees,
    }
}

/// Углы плоской поверхности на одном кадре файла.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FitKey {
    /// Момент файла, с которого виден этот кадр.
    pub at: SourceMoment,
    /// В первом кадре предмета, в долях ширины картинки.
    pub corners: Corners,
}

impl Wire for FitKey {
    type Model = ModelFitKey;

    fn read(self, around: &Around<'_>) -> Result<ModelFitKey, Fault> {
        Ok(ModelFitKey {
            at: field!(around, self.at, "at"),
            corners: field!(around, self.corners, "corners"),
        })
    }

    fn write(model: &ModelFitKey) -> Self {
        let ModelFitKey { at, corners } = model;
        Self {
            at: Wire::write(at),
            corners: Wire::write(corners),
        }
    }
}

/// Поверхность предмета, поставленная на разных кадрах.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SurfaceFit {
    /// Кадр, на котором углы поставили первыми.
    pub main: SourceMoment,
    pub keys: Vec<FitKey>,
}

/// Поверхность из файла: её может и не быть.
impl SurfaceFit {
    fn read(self, around: &Around<'_>) -> Result<ModelFit, Fault> {
        let keys = field!(around, self.keys, "keys");
        let main = field!(around, self.main, "main");
        ModelFit::restored(keys, main).ok_or_else(|| Fault::unreadable("surface"))
    }
}

pub(crate) fn surface_of(fit: &ModelFit) -> Option<SurfaceFit> {
    fit.main().map(|main| SurfaceFit {
        main: Wire::write(&main.at),
        keys: fit.keys().iter().map(FitKey::write).collect(),
    })
}

mirror! {
    /// Насколько найденному месту можно верить.
    enum TrustWord = Trust { Sure, Doubtful, Hidden }
}

/// Где предмет был на кадре файла.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathPoint {
    /// Момент файла, с которого виден этот кадр.
    pub from: SourceMoment,
    pub pose: ObjectPose,
    /// Углы рамки с учётом наклона.
    pub surface: Corners,
    /// Уверен ли поиск в наклоне.
    pub is_surface_sure: bool,
    pub trust: TrustWord,
}

impl Wire for PathPoint {
    type Model = ModelPathPoint;

    fn read(self, around: &Around<'_>) -> Result<ModelPathPoint, Fault> {
        Ok(ModelPathPoint {
            from: field!(around, self.from, "from"),
            pose: field!(around, self.pose, "pose"),
            surface: field!(around, self.surface, "surface"),
            is_surface_sure: self.is_surface_sure,
            trust: self.trust.read(around)?,
        })
    }

    fn write(model: &ModelPathPoint) -> Self {
        let ModelPathPoint {
            from,
            pose,
            surface,
            is_surface_sure,
            trust,
        } = model;
        Self {
            from: Wire::write(from),
            pose: Wire::write(pose),
            surface: Wire::write(surface),
            is_surface_sure: *is_surface_sure,
            trust: Wire::write(trust),
        }
    }
}

/// Путь предмета по кадрам файла, по порядку времени.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ObjectPath(pub Vec<PathPoint>);

impl Wire for ObjectPath {
    type Model = MotionPath;

    fn read(self, around: &Around<'_>) -> Result<MotionPath, Fault> {
        MotionPath::new(self.0.read(around)?).ok_or_else(|| Fault::unreadable("path"))
    }

    fn write(model: &MotionPath) -> Self {
        Self(model.points().iter().map(PathPoint::write).collect())
    }
}

/// Отслеженный предмет, которого в проекте ещё нет.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectSpec {
    pub name: String,
    pub source: MediaRef,
    /// Кадр файла, на котором предмет обвели.
    pub drawn_at: SourceMoment,
    pub outline: Outline,
    /// Плоская поверхность предмета. Не названа — это сама рамка.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<SurfaceFit>,
    pub path: ObjectPath,
    /// Кадры файла, которые человек поправил или проверил сам, по порядку.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checked: Vec<SourceMoment>,
    /// Клип, на котором предмет показали. Одно видео бывает в кадре дважды, и едут тогда за этой копией. Не назван — за ближайшей.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_on: Option<ClipRef>,
}

impl Wire for ObjectSpec {
    type Model = ModelSpec;

    fn read(self, around: &Around<'_>) -> Result<ModelSpec, Fault> {
        let outline = field!(around, self.outline, "outline");
        if !outline.is_sound() {
            return Err(Fault::unreadable("outline").inside("outline"));
        }
        let surface = match self.surface {
            None => ModelFit::default(),
            Some(surface) => {
                let surface = surface.read(around);
                surface.map_err(|fault| fault.inside("surface"))?
            }
        };
        let checked: Vec<_> = field!(around, self.checked, "checked");
        if !checked.is_sorted() {
            return Err(Fault::unreadable("order").inside("checked"));
        }
        Ok(ModelSpec {
            name: self.name,
            source: field!(around, self.source, "source"),
            drawn_at: field!(around, self.drawn_at, "drawn_at"),
            outline,
            surface,
            path: field!(around, self.path, "path"),
            checked,
            // По какому видео это найдено, знает документ.
            made_from: None,
            shown_on: field!(around, self.shown_on, "shown_on"),
        })
    }

    fn write(model: &ModelSpec) -> Self {
        let ModelSpec {
            name,
            source,
            drawn_at,
            outline,
            surface,
            path,
            checked,
            made_from: _,
            shown_on,
        } = model;
        Self {
            name: name.clone(),
            source: Wire::write(source),
            drawn_at: Wire::write(drawn_at),
            outline: Wire::write(outline),
            surface: surface_of(surface),
            path: Wire::write(path),
            checked: Wire::write(checked),
            shown_on: Wire::write(shown_on),
        }
    }
}

mirror! {
    /// Правка углов поверхности.
    enum FitEdit = document::model::tracking::FitEdit {
        /// Поставить углы на кадре, который виден в момент файла `at`.
        Put { at: SourceMoment, corners: Corners },
        /// Забыть углы этого кадра.
        Remove { at: SourceMoment },
        /// Поверхность снова сама рамка.
        Clear,
    }
}
