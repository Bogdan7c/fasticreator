//! Маски в файле проекта. Клип и эффект хранят их одинаково.
use super::{
    error::LoadError,
    keyframes::{AnimatedParameterFile, mask_animation_file, mask_animation_of},
    schema::is_default,
    tracking::{FollowFile, follow_file, follow_of},
};
use crate::model::{
    ids::MaskId,
    mask::{
        Contour, ContourPoint, Mask, MaskAnchor, MaskOperation, MaskOwner, MaskParameter,
        MaskSettings, MaskShape, MaskStack, MaskTemplate, MaskValues, MaskVector,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaskFile {
    pub id: u64,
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
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskShapeFile {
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
type ContourFile = Vec<[[f32; 2]; 3]>;

pub(super) fn masks_file(stack: &MaskStack) -> Vec<MaskFile> {
    stack.masks().iter().map(mask_file).collect()
}

fn mask_file(mask: &Mask) -> MaskFile {
    let settings = mask.settings();
    MaskFile {
        id: mask.id().value(),
        shape: match mask.shape() {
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
    }
}

fn contour_file(contour: &Contour) -> ContourFile {
    let pair = |vector: MaskVector| [vector.x, vector.y];
    let points = contour.points().iter();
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
        MaskShapeFile::Ellipse => MaskShape::Ellipse,
        MaskShapeFile::Rectangle => MaskShape::Rectangle,
        MaskShapeFile::Line => MaskShape::Line,
        MaskShapeFile::Contour => MaskShape::Contour,
        MaskShapeFile::Color => MaskShape::Color,
    };
    let broken = || LoadError::BrokenMask { mask: file.id };
    let mut values = MaskValues::default();
    for (name, value) in &file.values {
        // Незнакомая ручка — из более нового файла: остальная маска работает и без неё.
        if let Some(parameter) = MaskParameter::from_key(name) {
            values = values.with(parameter, *value);
        }
    }
    let contour = match shape {
        MaskShape::Contour => contour_of(&file.contour).ok_or_else(broken)?,
        MaskShape::Ellipse | MaskShape::Rectangle | MaskShape::Line | MaskShape::Color => {
            Contour::default()
        }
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
    };
    let mut mask = Mask::restored(
        MaskId::from_value(file.id),
        template,
        mask_animation_of(&file.animation, shape)?,
        poses.ok_or_else(broken)?,
    )
    .ok_or_else(broken)?;
    mask.set_follow(file.follow.as_ref().map(follow_of).transpose()?);
    Ok(mask)
}

fn contour_of(file: &ContourFile) -> Option<Contour> {
    let vector = |[x, y]: [f32; 2]| MaskVector::new(x, y);
    let points = file
        .iter()
        .map(|[position, handle_in, handle_out]| ContourPoint {
            position: vector(*position),
            handle_in: vector(*handle_in),
            handle_out: vector(*handle_out),
        });
    Contour::new(points.collect())
}
