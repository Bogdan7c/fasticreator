//! Перевод титров документа в язык движка. Проценты кегля становятся пикселями проекта здесь.
pub(crate) use crate::model::ruler::{letters_area, letters_on_frame, letters_shift};

use super::{
    plan::track::PlaybackClip,
    solids::Posed,
    timeline::{to_media_time, to_project_time},
};
use crate::model::mask::MaskVector;
use crate::model::motion::{self, MotionKind};
use crate::model::physics::Pieces;
use crate::model::project::ClipContent;
use crate::model::ruler::{parts_of, setting_of, wording_of};
use crate::model::text::{self, SpokenShape, TextInk, TextLayer, TextPresentation, TextStyle};
use crate::model::time::{Time, TimeRange};
use lettering::{Outlines, Typeset};
use measure::title::Setting;
use media_engine::{
    time::MediaTime,
    timeline::{
        Moment, PlateShape, Rgba, TextContent, TextCount, TextCountingSource, TextFall, TextFill,
        TextGlow, TextGradient, TextLook, TextLookSource, TextLooks, TextMotionSource, TextOutline,
        TextPart, TextPlate, TextPose, TextShadow, TextSpoken, TextUnit, UnitPoses,
    },
};
use std::sync::Arc;

/// Титр клипа. `presentation` — оформление, у старых клипов его может не быть.
pub(crate) fn text_content(text: &str, clip: &PlaybackClip) -> TextContent {
    let plain = TextPresentation::title();
    let presentation = clip.text_presentation().unwrap_or(&plain);
    let source = || Arc::new(TitleSource(clip.clone()));
    let moves = clip.falls_apart() || clip.motions().poses_something(clip.crowd());
    TextContent {
        look: if presentation.changes_over_time() || clip.changes_from_outside() {
            TextLooks::Animated(source())
        } else {
            TextLooks::Constant(engine_look(presentation.style()))
        },
        motion: moves.then(|| source() as Arc<dyn TextMotionSource>),
        word_starts: word_starts(text, presentation, clip.timeline()),
        counting: presentation
            .style()
            .counter
            .enabled
            .then(|| source() as Arc<dyn TextCountingSource>),
        ..still_content(text, presentation, presentation.style())
    }
}

/// Когда на монтаже звучит каждое слово. Титру без выделения это не нужно.
fn word_starts(text: &str, title: &TextPresentation, clip: TimeRange) -> Vec<MediaTime> {
    if !title.style().look.is_on(TextLayer::Spoken) {
        return Vec::new();
    }
    let starts = title.words().starts(text, clip.duration());
    let on_timeline =
        |local: Time| Time::from_ticks(clip.start().ticks().saturating_add(local.ticks()));
    starts
        .into_iter()
        .map(|local| to_media_time(on_timeline(local)))
        .collect()
}

/// Края одного знака набора: кольца в точках полосы.
pub(super) fn glyph_rings(set: &Typeset, number: usize) -> Vec<Vec<[f32; 2]>> {
    let Some(glyph) = set.glyphs.get(number) else {
        return Vec::new();
    };
    let contour = Outlines::default().contour(&set.faces[glyph.face], glyph.glyph, glyph.size);
    let place = |at: [f32; 2]| {
        [
            glyph.x + at[0] * glyph.size,
            glyph.baseline + at[1] * glyph.size,
        ]
    };
    let rings = figures::rings_of(&figures::Edges(contour.segments.clone())).into_iter();
    rings
        .map(|ring| ring.into_iter().map(place).collect())
        .collect()
}

/// Титр, каким он выглядит со стилем `style`, без движения.
fn still_content(text: &str, presentation: &TextPresentation, style: &TextStyle) -> TextContent {
    // Где стоят буквы, решает замер документа: рисуют по тем же числам.
    let wording = wording_of(text, presentation, style);
    TextContent {
        text: text.to_owned(),
        font: wording.font.into_owned(),
        parts: engine_parts(presentation.parts(), style),
        alignment: wording.alignment,
        placement: wording.placement,
        look: TextLooks::Constant(engine_look(style)),
        motion: None,
        word_starts: Vec::new(),
        digits: wording.digits,
        counting: None,
    }
}

fn engine_parts(parts: &text::TextParts, style: &TextStyle) -> Vec<TextPart> {
    let set = parts_of(parts, style).into_iter().zip(parts.as_slice());
    set.map(|(set, part)| TextPart {
        range: set.range,
        font: set.font.into_owned(),
        size_ratio: set.size_ratio,
        color: part.style.color.map(engine_color),
    })
    .collect()
}

/// Отвечает движку, как титр выглядит и где стоят его буквы. Ключи и движение считает модель.
#[derive(Debug)]
struct TitleSource(PlaybackClip);

impl TextCountingSource for TitleSource {
    fn text_at(&self, at: Moment<'_>) -> Option<(String, Vec<TextPart>)> {
        let worn = self.0.worn_at(at);
        let ClipContent::Text { text } = worn.content() else {
            return None;
        };
        let style = style_at(&worn, at.at);
        let (text, parts) = text::counted(text, worn.text_presentation()?.parts(), &style)?;
        Some((text, engine_parts(&parts, &style)))
    }
}

/// Стиль титра в момент монтажа.
fn style_at(clip: &PlaybackClip, at: MediaTime) -> TextStyle {
    let local = clip.local_time(to_project_time(at));
    let presentation = clip.text_presentation();
    presentation.map_or_else(TextStyle::default, |text| text.style_at(local))
}

/// Движок растит и вертит титр вокруг середины букв, а человек мог выбрать другую точку. Разницу
/// между ними даёт один сдвиг.
fn lean_on_pivot(clip: &PlaybackClip, pose: &mut TextPose, at: MediaTime) {
    let pivot = clip.style().pivot;
    if pivot == MaskVector::ZERO || (pose.scale, pose.rotation_degrees) == (1.0, 0.0) {
        return;
    }
    let Some(letters) = clip.letters_area(to_project_time(at)) else {
        return;
    };
    let arm = pivot.minus(letters.center);
    let turned = arm.turned(pose.rotation_degrees as f32);
    let kept = arm.minus(turned.times(pose.scale as f32));
    pose.offset[0] += f64::from(kept.x);
    pose.offset[1] += f64::from(kept.y);
}

impl TextLookSource for TitleSource {
    fn look_at(&self, at: Moment<'_>) -> TextLook {
        engine_look(&style_at(&self.0.worn_at(at), at.at))
    }
}

impl TextMotionSource for TitleSource {
    fn poses_at(&self, at: Moment<'_>, count: &TextCount) -> Vec<UnitPoses> {
        let clip = self.0.worn_at(at);
        if !clip.falls_apart() {
            return motion_poses(&clip, at.at, count);
        }
        standing_poses(&clip, at.at, count)
    }

    fn fall_at(&self, at: Moment<'_>, _: &TextCount) -> Option<TextFall> {
        let clip = self.0.worn_at(at);
        let moment = to_project_time(at.at);
        let unit =
            fallen_unit(&clip).filter(|_| clip.falls_apart() && clip.is_let_go_at(moment))?;
        let Posed { posture, pace } = clip.posture_at(moment)?;
        Some(TextFall {
            unit,
            posture,
            pace,
        })
    }

    fn most_blur(&self, at: Moment<'_>) -> f64 {
        let clip = self.0.worn_at(at);
        // Размытия нескольких движений складываются: запас нужен под худший случай.
        let moves = clip.motions().active();
        let blurs = moves.filter_map(|one| match one.kind() {
            MotionKind::Move { movement, .. } => Some(movement.pose.blur),
            _ => None,
        });
        percent(blurs.sum()) * f64::from(style_at(&clip, at.at).format.size)
    }
}

/// Позы букв титра, который распадается на тела, пока физика его не тронула: собственные движения, а поверх — место
/// самого клипа. Картинка такого титра стоит в кадре неподвижно, иначе упавшие буквы срезал бы её край.
pub(super) fn standing_poses(
    clip: &PlaybackClip,
    at: MediaTime,
    count: &TextCount,
) -> Vec<UnitPoses> {
    let look = clip.posed_look_at(to_project_time(at));
    let [wide, tall] = look.scale.map(f64::from);
    let place = TextPose {
        offset: [f64::from(look.middle.x), f64::from(look.middle.y)],
        scale: tall,
        stretch: if tall > 0.0 { wide / tall } else { 1.0 },
        about: Some([0.0; 2]),
        rotation_degrees: f64::from(look.style.rotation),
        blur: 0.0,
        opacity: 1.0,
    };
    let mut poses = motion_poses(clip, at, count);
    poses.push(UnitPoses {
        unit: TextUnit::Whole,
        poses: vec![place],
    });
    poses
}

/// На какие части физика делит титр. `None` — он цел.
fn fallen_unit(clip: &PlaybackClip) -> Option<TextUnit> {
    match clip.body_pieces()? {
        Pieces::Whole => None,
        Pieces::Words => Some(TextUnit::Word),
        Pieces::Letters => Some(TextUnit::Letter),
    }
}

/// Собственные движения титра, буква за буквой.
fn motion_poses(clip: &PlaybackClip, at: MediaTime, count: &TextCount) -> Vec<UnitPoses> {
    let local = clip.local_time(to_project_time(at));
    let size = f64::from(style_at(clip, at).format.size);
    // Сдвиг в долях кегля ужатым буквам нужен тоже ужатый.
    let size = size * count.scale;
    let count = |unit| count.of(engine_unit(unit));
    let length = clip.timeline().duration();
    let moves = clip.motions().poses_at(local, length, clip.crowd(), count);
    moves
        .into_iter()
        .map(|part| UnitPoses {
            unit: engine_unit(part.unit),
            poses: part
                .poses
                .iter()
                .map(|pose| {
                    let mut placed = engine_pose(pose, size);
                    if matches!(
                        part.unit,
                        motion::TextUnit::Whole | motion::TextUnit::Part | motion::TextUnit::Copy
                    ) {
                        lean_on_pivot(clip, &mut placed, at);
                    }
                    placed
                })
                .collect(),
        })
        .collect()
}

fn percent(value: f32) -> f64 {
    f64::from(value) / 100.0
}

const fn engine_unit(unit: motion::TextUnit) -> TextUnit {
    match unit {
        motion::TextUnit::Letter => TextUnit::Letter,
        motion::TextUnit::Word => TextUnit::Word,
        motion::TextUnit::Line => TextUnit::Line,
        // Деталей у титра нет, а без копий он один: движется целиком.
        motion::TextUnit::Whole | motion::TextUnit::Part | motion::TextUnit::Copy => {
            TextUnit::Whole
        }
    }
}

fn engine_pose(pose: &motion::Pose, size: f64) -> TextPose {
    TextPose {
        offset: [percent(pose.x) * size, percent(pose.y) * size],
        scale: percent(pose.scale),
        stretch: 1.0,
        about: None,
        rotation_degrees: f64::from(pose.rotation),
        blur: percent(pose.blur) * size,
        opacity: percent(pose.opacity),
    }
}

const fn engine_color(color: text::TextColor) -> Rgba {
    Rgba {
        red: color.red(),
        green: color.green(),
        blue: color.blue(),
        alpha: color.alpha(),
    }
}

fn engine_look(style: &TextStyle) -> TextLook {
    let look = &style.look;
    let Setting {
        size,
        room,
        letter_spacing,
        line_spacing,
    } = setting_of(style);
    let share = |value: f32| percent(value) * size;
    let color = |layer| engine_color(look.ink(TextInk::Layer(layer)));
    TextLook {
        size,
        room,
        letter_spacing,
        line_spacing,
        fill: TextFill {
            color: engine_color(look.color),
            gradient: look.gradient.enabled.then(|| TextGradient {
                to: color(TextLayer::Gradient),
                angle_degrees: f64::from(look.gradient.angle),
            }),
        },
        blur: share(look.blur),
        outline: look.outline.enabled.then(|| TextOutline {
            color: color(TextLayer::Outline),
            width: share(look.outline.width),
        }),
        glow: look.glow.enabled.then(|| TextGlow {
            color: color(TextLayer::Glow),
            radius: share(look.glow.radius),
        }),
        shadow: look.shadow.enabled.then(|| {
            let (sin, cos) = f64::from(look.shadow.angle).to_radians().sin_cos();
            let distance = share(look.shadow.distance);
            TextShadow {
                color: color(TextLayer::Shadow),
                offset: [cos * distance, sin * distance],
                blur: share(look.shadow.blur),
            }
        }),
        plate: look.plate.enabled.then(|| TextPlate {
            color: color(TextLayer::Plate),
            shape: match look.plate.shape {
                text::PlateShape::Block => PlateShape::Block,
                text::PlateShape::Line => PlateShape::Line,
                text::PlateShape::Word => PlateShape::Word,
            },
            padding: share(look.plate.padding),
            roundness: percent(look.plate.roundness),
        }),
        spoken: look.spoken.enabled.then(|| {
            let color = color(TextLayer::Spoken);
            match look.spoken.shape {
                SpokenShape::Letters => TextSpoken::Letters(color),
                SpokenShape::Said => TextSpoken::Said(color),
                SpokenShape::Plate => TextSpoken::Plate(TextPlate {
                    color,
                    shape: PlateShape::Word,
                    padding: share(look.spoken.padding),
                    roundness: percent(look.spoken.roundness),
                }),
            }
        }),
    }
}

#[cfg(test)]
#[path = "titles_tests.rs"]
mod tests;
