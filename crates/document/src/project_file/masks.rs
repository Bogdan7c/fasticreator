//! Маски в файле проекта. Клип и эффект хранят их одинаково.
use super::numbers::Number;
use super::read::mark_of;
use super::{
    error::LoadError,
    keyframes::{AnimatedParameterFile, mask_animation_file, mask_animation_of},
    schema::is_default,
    seen_cells,
    tracking::{FollowFile, follow_file, follow_of},
};
use crate::file_stamp::ContentMark;
use crate::model::{
    ids::MaskId,
    mask::{
        ClueSide, Contour, ContourPoint, FixAction, FixFigure, FixStroke, Mask, MaskAnchor,
        MaskObject, MaskOperation, MaskOwner, MaskParameter, MaskSettings, MaskShape, MaskStack,
        MaskTemplate, MaskValues, MaskVector, ObjectClue, ObjectEdge, ObjectFix,
    },
    time::Time,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaskFile {
    pub id: Number,
    pub shape: MaskShapeFile,
    #[serde(default, skip_serializing_if = "is_default")]
    pub disabled: bool,
    /// Что маска делает с прежними в списке.
    #[serde(default, skip_serializing_if = "is_default")]
    pub operation: MaskOperationFile,
    /// Маска стоит в кадре, а не едет с клипом.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fixed_in_frame: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub inverted: bool,
    /// Ручки по именам; отсутствующая стоит на заводском значении.
    #[serde(default)]
    pub values: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contour: ContourFile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile>,
    /// Формы контура по порядку ключей ручки `path`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub poses: Vec<ContourFile>,
    /// Предмет, за которым маска едет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<FollowFile>,
    /// Предмет, который вырезан.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<MaskObjectFile>,
}

/// Как человек показал предмет. Место — в долях сторон кадра файла.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaskObjectFile {
    /// Время исходника, как и у самого клипа.
    pub shown_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f32; 2]>,
    /// Точки того, чего в маске быть не должно.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<[f32; 2]>,
    /// Какое из прочтений сети выбрано.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<u8>,
    pub edge: ObjectEdgeFile,
    /// Кадры, поправленные руками.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<ObjectFixFile>,
    /// Примета содержимого файла, на котором предмет показали. В старых проектах её нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_from: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectFixFile {
    pub at: i64,
    /// Клеток в стороне формы.
    pub side: u32,
    /// Форма до правки: сжатые доли клеток в base64.
    pub shape: String,
    pub strokes: Vec<FixStrokeFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixStrokeFile {
    pub action: FixActionFile,
    /// Половина ширины кисти в долях высоты кадра. Без неё это край, который потянули.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<f32>,
    /// Как далеко потянутый край вправе уйти к настоящему краю предмета.
    #[serde(default, skip_serializing_if = "is_default")]
    pub snap: f32,
    pub points: Vec<[f32; 2]>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixActionFile {
    Add,
    Remove,
    Hair,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectEdgeFile {
    Hard,
    Soft,
    Hair,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskShapeFile {
    Object,
    Ellipse,
    Rectangle,
    Line,
    Contour,
    Color,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskOperationFile {
    #[default]
    Add,
    Subtract,
    Intersect,
}

/// Точки: место, ручка к предыдущей точке, ручка к следующей — по x и y.
pub(super) type ContourFile = Vec<[[f32; 2]; 3]>;

pub(super) fn masks_file(stack: &MaskStack) -> Vec<MaskFile> {
    stack.masks().iter().map(mask_file).collect()
}

fn mask_file(mask: &Mask) -> MaskFile {
    let settings = mask.settings();
    MaskFile {
        id: mask.id().into(),
        shape: match mask.shape() {
            MaskShape::Object => MaskShapeFile::Object,
            MaskShape::Ellipse => MaskShapeFile::Ellipse,
            MaskShape::Rectangle => MaskShapeFile::Rectangle,
            MaskShape::Line => MaskShapeFile::Line,
            MaskShape::Contour => MaskShapeFile::Contour,
            MaskShape::Color => MaskShapeFile::Color,
        },
        disabled: !settings.enabled,
        operation: match settings.operation {
            MaskOperation::Add => MaskOperationFile::Add,
            MaskOperation::Subtract => MaskOperationFile::Subtract,
            MaskOperation::Intersect => MaskOperationFile::Intersect,
        },
        fixed_in_frame: settings.anchor == MaskAnchor::Frame,
        inverted: settings.inverted,
        values: mask
            .parameters()
            // Форма хранится точками, а не числом.
            .filter(|parameter| *parameter != MaskParameter::Path)
            .map(|parameter| (parameter.key().to_owned(), mask.values().get(parameter)))
            .collect(),
        contour: contour_file(mask.contour()),
        animation: mask_animation_file(mask.keyframes()),
        poses: mask.poses().iter().map(contour_file).collect(),
        follow: mask.follow().map(follow_file),
        object: mask
            .object()
            .map(|object| object_file(object, mask.made_from())),
    }
}

fn object_file(object: &MaskObject, made_from: Option<ContentMark>) -> MaskObjectFile {
    let points = |side| {
        let own = object.clues.iter().filter(move |clue| clue.side == side);
        own.map(|clue| clue.at).collect()
    };
    MaskObjectFile {
        shown_at: object.shown_at.ticks(),
        frame: object.frame,
        points: points(ClueSide::Object),
        extra: points(ClueSide::Extra),
        reading: object.reading,
        edge: match object.edge {
            ObjectEdge::Hard => ObjectEdgeFile::Hard,
            ObjectEdge::Soft => ObjectEdgeFile::Soft,
            ObjectEdge::Hair => ObjectEdgeFile::Hair,
        },
        fixes: object.fixes.iter().map(fix_file).collect(),
        made_from: made_from.map(|mark| mark.to_string()),
    }
}

fn fix_file(fix: &ObjectFix) -> ObjectFixFile {
    let stroke = |stroke: &FixStroke| {
        let (reach, snap) = match stroke.figure {
            FixFigure::Brush { reach } => (Some(reach), 0.0),
            FixFigure::Pulled { snap } => (None, snap),
        };
        FixStrokeFile {
            action: match stroke.action {
                FixAction::Add => FixActionFile::Add,
                FixAction::Remove => FixActionFile::Remove,
                FixAction::Hair => FixActionFile::Hair,
            },
            reach,
            snap,
            points: stroke.points.clone(),
        }
    };
    ObjectFixFile {
        at: fix.at.ticks(),
        side: fix.shape.side(),
        shape: STANDARD.encode(seen_cells::pack(&fix.shape)),
        strokes: fix.strokes.iter().map(stroke).collect(),
    }
}

/// `None` — форма правки испорчена.
fn fix_of(file: &ObjectFixFile) -> Option<ObjectFix> {
    let packed = STANDARD.decode(&file.shape).ok()?;
    let shape = seen_cells::unpack(file.side, &packed)?;
    let strokes = file.strokes.iter().map(|stroke| FixStroke {
        action: match stroke.action {
            FixActionFile::Add => FixAction::Add,
            FixActionFile::Remove => FixAction::Remove,
            FixActionFile::Hair => FixAction::Hair,
        },
        figure: match stroke.reach {
            Some(reach) => FixFigure::Brush { reach },
            None => FixFigure::Pulled { snap: stroke.snap },
        },
        points: stroke.points.clone(),
    });
    Some(ObjectFix {
        at: Time::from_ticks(file.at),
        shape,
        strokes: strokes.collect(),
    })
}

/// `None` — одна из правок испорчена.
fn object_of(file: &MaskObjectFile) -> Option<MaskObject> {
    let clues = |points: &[[f32; 2]], side| -> Vec<ObjectClue> {
        let points = points.iter();
        points.map(|at| ObjectClue { at: *at, side }).collect()
    };
    let fixes: Option<Vec<_>> = file.fixes.iter().map(fix_of).collect();
    Some(MaskObject {
        shown_at: Time::from_ticks(file.shown_at),
        frame: file.frame,
        // Порядок точек на ответ сети не влияет.
        clues: [
            clues(&file.points, ClueSide::Object),
            clues(&file.extra, ClueSide::Extra),
        ]
        .concat(),
        reading: file.reading,
        edge: match file.edge {
            ObjectEdgeFile::Hard => ObjectEdge::Hard,
            ObjectEdgeFile::Soft => ObjectEdge::Soft,
            ObjectEdgeFile::Hair => ObjectEdge::Hair,
        },
        fixes: fixes?,
    })
}

fn contour_file(contour: &Contour) -> ContourFile {
    points_file(contour.points())
}

/// Точки с усами: контур маски или путь пера.
pub(super) fn points_file(points: &[ContourPoint]) -> ContourFile {
    let pair = |vector: MaskVector| [vector.x, vector.y];
    let points = points.iter();
    points
        .map(|point| {
            [
                pair(point.position),
                pair(point.handle_in),
                pair(point.handle_out),
            ]
        })
        .collect()
}

pub(super) fn masks_of(files: &[MaskFile], owner: MaskOwner) -> Result<MaskStack, LoadError> {
    let masks: Result<Vec<_>, _> = files.iter().map(mask_of).collect();
    let masks = masks?;
    if let Some(alien) = masks.iter().find(|mask| !mask.shape().fits(owner)) {
        let mask = alien.id().value();
        return Err(LoadError::BrokenMask { mask });
    }
    Ok(MaskStack::from_masks(masks))
}

fn mask_of(file: &MaskFile) -> Result<Mask, LoadError> {
    let shape = match file.shape {
        MaskShapeFile::Object => MaskShape::Object,
        MaskShapeFile::Ellipse => MaskShape::Ellipse,
        MaskShapeFile::Rectangle => MaskShape::Rectangle,
        MaskShapeFile::Line => MaskShape::Line,
        MaskShapeFile::Contour => MaskShape::Contour,
        MaskShapeFile::Color => MaskShape::Color,
    };
    let broken = || LoadError::BrokenMask {
        mask: file.id.get(),
    };
    let mut values = MaskValues::default();
    for (name, value) in &file.values {
        // Незнакомая ручка — из более нового файла: остальная маска работает и без неё.
        if let Some(parameter) = MaskParameter::from_key(name) {
            values = values.with(parameter, *value);
        }
    }
    let contour = match shape {
        MaskShape::Contour => contour_of(&file.contour).ok_or_else(broken)?,
        MaskShape::Object
        | MaskShape::Ellipse
        | MaskShape::Rectangle
        | MaskShape::Line
        | MaskShape::Color => Contour::default(),
    };
    let poses: Option<Vec<_>> = file.poses.iter().map(contour_of).collect();
    let template = MaskTemplate {
        shape,
        settings: MaskSettings {
            enabled: !file.disabled,
            operation: match file.operation {
                MaskOperationFile::Add => MaskOperation::Add,
                MaskOperationFile::Subtract => MaskOperation::Subtract,
                MaskOperationFile::Intersect => MaskOperation::Intersect,
            },
            anchor: if file.fixed_in_frame {
                MaskAnchor::Frame
            } else {
                MaskAnchor::Clip
            },
            inverted: file.inverted,
        },
        values,
        contour,
        // Без предмета маска-предмет не полна, и ниже это станет ошибкой чтения.
        object: file.object.as_ref().and_then(object_of),
    };
    if shape == MaskShape::Object && !template.is_complete() {
        return Err(broken());
    }
    let mut mask = Mask::restored(
        MaskId::from(file.id),
        template,
        mask_animation_of(&file.animation, shape)?,
        poses.ok_or_else(broken)?,
    )
    .ok_or_else(broken)?;
    mask.set_follow(file.follow.as_ref().map(follow_of).transpose()?);
    let object = file.object.as_ref();
    mask.set_made_from(object.and_then(|own| mark_of(own.made_from.as_deref())));
    Ok(mask)
}

fn contour_of(file: &ContourFile) -> Option<Contour> {
    Contour::new(points_of(file))
}

pub(super) fn points_of(file: &ContourFile) -> Vec<ContourPoint> {
    let vector = |[x, y]: [f32; 2]| MaskVector::new(x, y);
    file.iter()
        .map(|[position, handle_in, handle_out]| ContourPoint {
            position: vector(*position),
            handle_in: vector(*handle_in),
            handle_out: vector(*handle_out),
        })
        .collect()
}
