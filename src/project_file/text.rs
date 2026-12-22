//! Титры в файле проекта.
//!
//! Простой титр пишется так же, как в первой версии: размер, цвет и выравнивание. Всё остальное
//! лежит в отдельных полях, и файл с ними получает более новую версию формата.
use super::{
    error::LoadError,
    keyframes::{EasingFile, easing_file, easing_of, text_animation_file, text_animation_of},
    schema::{
        SubtitleOriginFile, TextAlignmentFile, TextColorFile, TextKindFile, TextPresentationFile,
        TextStyleFile, is_default,
    },
};
use crate::model::{
    keyframe::KeyframeError,
    text::{
        CycleKind, MoveOrder, PartStyle, PlateShape, SpokenShape, SubtitleOrigin, TextAlignment,
        TextColor, TextCycle, TextFont, TextFormat, TextInk, TextKind, TextLayer, TextLook,
        TextMotion, TextMove, TextParameter, TextPart, TextParts, TextPose, TextPresentation,
        TextStyle, TextUnit, WordTime, WordTimes,
    },
    time::Time,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Оформление, которого не знала первая версия файла.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextDesignFile {
    pub family: String,
    pub weight: u16,
    #[serde(default, skip_serializing_if = "is_default")]
    pub italic: bool,
    /// Ручки по именам; отсутствующая стоит на заводском значении.
    #[serde(default)]
    pub values: BTreeMap<String, f32>,
    /// Цвета частей оформления по именам.
    #[serde(default)]
    pub colors: BTreeMap<String, TextColorFile>,
    /// Включённые части оформления.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plate: Option<PlateShapeFile>,
    /// Чем выделяется звучащее слово; нет — заводским способом.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spoken: Option<SpokenShapeFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlateShapeFile {
    Block,
    Line,
    Word,
}

/// Отрезок текста и время от начала клипа, когда он звучит.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WordTimeFile {
    pub text_start: usize,
    pub text_end: usize,
    pub start_ticks: i64,
    pub end_ticks: i64,
}

/// Отрезок текста со своим видом: пишется только то, чем он отличается.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextPartFile {
    pub start: usize,
    pub end: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<TextColorFile>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TextMotionFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrance: Option<TextMoveFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<TextMoveFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<TextCycleFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextMoveFile {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub rotation: f32,
    pub blur: f32,
    pub opacity: f32,
    pub unit: TextUnitFile,
    pub order: MoveOrderFile,
    pub duration_ticks: i64,
    pub overlap: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easing: Option<EasingFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextCycleFile {
    pub kind: CycleKindFile,
    pub unit: TextUnitFile,
    pub strength: f32,
    pub period_ticks: i64,
}

/// Связывает перечисление документа с его записью в файле в обе стороны.
macro_rules! named_in_file {
    ($file:ident, $model:ident: $($variant:ident),+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $file { $($variant),+ }

        impl From<$model> for $file {
            fn from(value: $model) -> Self {
                match value { $($model::$variant => Self::$variant),+ }
            }
        }

        impl From<$file> for $model {
            fn from(value: $file) -> Self {
                match value { $($file::$variant => Self::$variant),+ }
            }
        }
    };
}

named_in_file!(SpokenShapeFile, SpokenShape: Letters, Said, Plate);
named_in_file!(TextUnitFile, TextUnit: Letter, Word, Line, Whole);
named_in_file!(MoveOrderFile, MoveOrder: Forward, Backward, FromCenter, ToCenter, Random);
named_in_file!(CycleKindFile, CycleKind: Pulse, Wave, Swing, Shake, Blink);

/// Имена частей оформления в файле. Менять нельзя: старые проекты потеряют вид.
const LAYERS: [(TextLayer, &str); 6] = [
    (TextLayer::Gradient, "gradient"),
    (TextLayer::Outline, "outline"),
    (TextLayer::Glow, "glow"),
    (TextLayer::Shadow, "shadow"),
    (TextLayer::Plate, "plate"),
    (TextLayer::Spoken, "spoken"),
];

/// Ручки прозрачности не пишутся: она уже есть в цвете.
fn stored_values() -> impl Iterator<Item = TextParameter> {
    TextParameter::ALL.into_iter().filter(|parameter| {
        !matches!(
            parameter,
            TextParameter::FillOpacity
                | TextParameter::OutlineOpacity
                | TextParameter::GlowOpacity
                | TextParameter::ShadowOpacity
                | TextParameter::PlateOpacity
                | TextParameter::SpokenOpacity
        )
    })
}

/// Помещается ли титр в запись первой версии.
pub(super) fn is_simple(presentation: &TextPresentation) -> bool {
    design_file(presentation.style()).is_none()
        && presentation.parts().is_empty()
        && presentation.motion().is_still()
        && !presentation.keyframes().is_animated()
        && presentation.words().is_empty()
}

/// Знает ли титр что-то о словах, которые звучат: прежний редактор потерял бы это молча.
pub(super) fn is_spoken(presentation: &TextPresentation) -> bool {
    let look = &presentation.style().look;
    !presentation.words().is_empty() || look.spoken != TextLook::default().spoken
}

pub(super) fn text_presentation_file(presentation: &TextPresentation) -> TextPresentationFile {
    let motion = presentation.motion();
    TextPresentationFile {
        kind: match presentation.kind() {
            TextKind::Title => TextKindFile::Title,
            TextKind::Subtitle { origin } => TextKindFile::Subtitle {
                origin: match origin {
                    SubtitleOrigin::Manual => SubtitleOriginFile::Manual,
                    SubtitleOrigin::Automatic => SubtitleOriginFile::Automatic,
                },
            },
        },
        style: basic_file(presentation.style()),
        design: design_file(presentation.style()),
        parts: presentation
            .parts()
            .as_slice()
            .iter()
            .map(part_file)
            .collect(),
        motion: (!motion.is_still()).then(|| motion_file(motion)),
        animation: text_animation_file(presentation.keyframes()),
        words: presentation
            .words()
            .as_slice()
            .iter()
            .map(|word| WordTimeFile {
                text_start: word.text.start,
                text_end: word.text.end,
                start_ticks: word.start.ticks(),
                end_ticks: word.end.ticks(),
            })
            .collect(),
    }
}

pub(super) fn text_presentation_of(
    file: &TextPresentationFile,
    text: &str,
) -> Result<TextPresentation, LoadError> {
    let kind = match file.kind {
        TextKindFile::Title => TextKind::Title,
        TextKindFile::Subtitle { origin } => TextKind::Subtitle {
            origin: match origin {
                SubtitleOriginFile::Manual => SubtitleOrigin::Manual,
                SubtitleOriginFile::Automatic => SubtitleOrigin::Automatic,
            },
        },
    };
    let parts = file.parts.iter().map(part_of);
    let parts = parts.collect::<Result<_, _>>()?;
    let motion = file.motion.as_ref().map(motion_of).transpose()?;
    let words = file.words.iter().map(|word| WordTime {
        text: word.text_start..word.text_end,
        start: Time::from_ticks(word.start_ticks),
        end: Time::from_ticks(word.end_ticks),
    });
    let words = words.collect();
    Ok(
        TextPresentation::new(kind, style_of(&file.style, file.design.as_ref())?)
            .with_parts(TextParts::restore(parts, text).ok_or(LoadError::BrokenTextPart)?)
            .with_motion(motion.unwrap_or_default())
            .with_keyframes(text_animation_of(&file.animation)?)
            .with_words(WordTimes::restore(words, text).ok_or(LoadError::BrokenTextPart)?),
    )
}

pub(crate) fn basic_file(style: &TextStyle) -> TextStyleFile {
    TextStyleFile {
        font_size_points: style.format.size.round() as u16,
        color: color_file(style.look.color),
        alignment: match style.format.alignment {
            TextAlignment::Left => TextAlignmentFile::Left,
            TextAlignment::Center => TextAlignmentFile::Center,
            TextAlignment::Right => TextAlignmentFile::Right,
        },
    }
}

fn basic_of(file: &TextStyleFile) -> TextStyle {
    TextStyle {
        format: TextFormat {
            size: f32::from(file.font_size_points),
            alignment: match file.alignment {
                TextAlignmentFile::Left => TextAlignment::Left,
                TextAlignmentFile::Center => TextAlignment::Center,
                TextAlignmentFile::Right => TextAlignment::Right,
            },
            ..TextFormat::default()
        },
        look: TextLook {
            color: color_of(file.color),
            ..TextLook::default()
        },
    }
}

/// Полная запись стиля. `None` — хватает размера, цвета и выравнивания.
pub(crate) fn design_file(style: &TextStyle) -> Option<TextDesignFile> {
    if basic_of(&basic_file(style)) == *style {
        return None;
    }
    let font = &style.format.font;
    let look = &style.look;
    Some(TextDesignFile {
        family: font.family.clone(),
        weight: font.weight,
        italic: font.italic,
        values: stored_values()
            .map(|parameter| (parameter.key().to_owned(), parameter.read(style)))
            .collect(),
        colors: LAYERS
            .into_iter()
            .map(|(layer, name)| (name.to_owned(), color_file(look.ink(TextInk::Layer(layer)))))
            .collect(),
        layers: LAYERS
            .into_iter()
            .filter(|(layer, _)| look.is_on(*layer))
            .map(|(_, name)| name.to_owned())
            .collect(),
        plate: Some(match look.plate.shape {
            PlateShape::Block => PlateShapeFile::Block,
            PlateShape::Line => PlateShapeFile::Line,
            PlateShape::Word => PlateShapeFile::Word,
        }),
        spoken: Some(look.spoken.shape.into()),
    })
}

pub(crate) fn style_of(
    basic: &TextStyleFile,
    design: Option<&TextDesignFile>,
) -> Result<TextStyle, LoadError> {
    let mut style = basic_of(basic);
    let Some(design) = design else {
        return Ok(style);
    };
    style.format.font = TextFont {
        family: design.family.clone(),
        weight: design.weight,
        italic: design.italic,
    };
    for parameter in stored_values() {
        if let Some(value) = design.values.get(parameter.key()) {
            parameter.write(&mut style, finite(*value)?);
        }
    }
    for (layer, name) in LAYERS {
        if let Some(color) = design.colors.get(name) {
            style.look.set_ink(TextInk::Layer(layer), color_of(*color));
        }
        let on = design.layers.iter().any(|on| on == name);
        style.look.switch(layer, on);
    }
    if let Some(shape) = design.plate {
        style.look.plate.shape = match shape {
            PlateShapeFile::Block => PlateShape::Block,
            PlateShapeFile::Line => PlateShape::Line,
            PlateShapeFile::Word => PlateShape::Word,
        };
    }
    if let Some(shape) = design.spoken {
        style.look.spoken.shape = shape.into();
    }
    Ok(style)
}

fn color_file(color: TextColor) -> TextColorFile {
    TextColorFile {
        red: color.red(),
        green: color.green(),
        blue: color.blue(),
        alpha: color.alpha(),
    }
}

const fn color_of(file: TextColorFile) -> TextColor {
    TextColor::rgba(file.red, file.green, file.blue, file.alpha)
}

fn finite(value: f32) -> Result<f32, LoadError> {
    value
        .is_finite()
        .then_some(value)
        .ok_or(LoadError::Keyframe(KeyframeError::NotFiniteValue))
}

fn part_file(part: &TextPart) -> TextPartFile {
    let style = &part.style;
    TextPartFile {
        start: part.range.start,
        end: part.range.end,
        family: style.family.clone(),
        weight: style.weight,
        italic: style.italic,
        size: style.size,
        color: style.color.map(color_file),
    }
}

fn part_of(file: &TextPartFile) -> Result<TextPart, LoadError> {
    Ok(TextPart {
        range: file.start..file.end,
        style: PartStyle {
            family: file.family.clone(),
            weight: file.weight,
            italic: file.italic,
            size: file.size.map(finite).transpose()?,
            color: file.color.map(color_of),
        },
    })
}

pub(crate) fn motion_file(motion: &TextMotion) -> TextMotionFile {
    let movement = |part: TextMove| TextMoveFile {
        x: part.pose.x,
        y: part.pose.y,
        scale: part.pose.scale,
        rotation: part.pose.rotation,
        blur: part.pose.blur,
        opacity: part.pose.opacity,
        unit: part.unit.into(),
        order: part.order.into(),
        duration_ticks: part.duration.ticks(),
        overlap: part.overlap,
        easing: easing_file(part.easing),
    };
    TextMotionFile {
        entrance: motion.entrance.map(movement),
        exit: motion.exit.map(movement),
        cycle: motion.cycle.map(|cycle| TextCycleFile {
            kind: cycle.kind.into(),
            unit: cycle.unit.into(),
            strength: cycle.strength,
            period_ticks: cycle.period.ticks(),
        }),
    }
}

pub(crate) fn motion_of(file: &TextMotionFile) -> Result<TextMotion, LoadError> {
    // Отрицательная длительность пустила бы время назад.
    let length = |ticks: i64| Time::from_ticks(ticks.max(0));
    let movement = |part: TextMoveFile| {
        Ok(TextMove {
            pose: TextPose {
                x: finite(part.x)?,
                y: finite(part.y)?,
                scale: finite(part.scale)?,
                rotation: finite(part.rotation)?,
                blur: finite(part.blur)?,
                opacity: finite(part.opacity)?,
            },
            unit: part.unit.into(),
            order: part.order.into(),
            duration: length(part.duration_ticks),
            overlap: finite(part.overlap)?,
            easing: easing_of(part.easing)?,
        })
    };
    let cycle = |cycle: TextCycleFile| {
        Ok(TextCycle {
            kind: cycle.kind.into(),
            unit: cycle.unit.into(),
            strength: finite(cycle.strength)?,
            period: length(cycle.period_ticks),
        })
    };
    Ok(TextMotion {
        entrance: file.entrance.map(movement).transpose()?,
        exit: file.exit.map(movement).transpose()?,
        cycle: file.cycle.map(cycle).transpose()?,
    })
}
