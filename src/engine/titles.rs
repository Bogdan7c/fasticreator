//! Перевод титров документа в язык движка. Проценты кегля становятся пикселями проекта здесь.
use super::{
    letter_measures::{Letters, letters_of},
    plan::track::PlaybackClip,
    timeline::{mesh_of, to_media_time, to_project_time},
};
use crate::model::mask::MaskVector;
use crate::model::motion::{self, MotionKind};
use crate::model::physics::Pieces;
use crate::model::project::{Clip, ClipContent, LaidArea};
use crate::model::settings::FrameSize;
use crate::model::text::{
    self, Overflow, SpokenShape, TextEdit, TextInk, TextLayer, TextPresentation, TextStyle,
};
use crate::model::time::{Time, TimeRange};
use lettering::{Fonts, Outlines, Rect, Typeset};
use media_engine::{
    render::{text_origin, typeset},
    time::MediaTime,
    timeline::{
        Digits, Moment, PixelSize, PlateShape, Rgba, TextAlignment, TextContent, TextCount,
        TextCountingSource, TextFill, TextFont, TextGlow, TextGradient, TextLook, TextLookSource,
        TextLooks, TextMotionSource, TextOutline, TextPart, TextPlacement, TextPlate, TextPose,
        TextRoom, TextShadow, TextSpoken, TextUnit, UnitBends, UnitPoses,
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

/// Буквы титра в кадре проекта и левый верхний угол их полосы. Их ставит тот же набор, что рисует
/// кадр, поэтому курсор набора в просмотре стоит точно у своей буквы.
pub(crate) fn letters_on_frame(
    text: &str,
    presentation: &TextPresentation,
    style: &TextStyle,
    frame: FrameSize,
) -> (Typeset, [f64; 2]) {
    let frame = PixelSize {
        width: frame.width(),
        height: frame.height(),
    };
    let content = still_content(text, presentation, style);
    let set = typeset(Fonts::shared(), &content, &engine_look(style), frame);
    let origin = text_origin(&content, &set, frame);
    (set, origin)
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

/// Где стоят буквы титра, пока его ручки не тронуты: от середины кадра, как считает [`LaidArea`].
/// `None` — букв нет.
pub(crate) fn letters_area(clip: &Clip, at: Time, frame: FrameSize) -> Option<LaidArea> {
    measured(clip, at, frame, |letters| letters.bounds)
}

/// То же без хвостов под строкой: от верха заглавных до опорной линии. По этому месту плашка держит
/// отступы.
pub(super) fn letters_box(clip: &Clip, at: Time, frame: FrameSize) -> Option<LaidArea> {
    measured(clip, at, frame, |letters| letters.letter_box)
}

/// Ширина самого длинного слова титра, если его ничто не теснит. `None` — букв нет.
pub(crate) fn widest_word(clip: &Clip, at: Time, frame: FrameSize) -> Option<f32> {
    let ClipContent::Text { text } = clip.content() else {
        return None;
    };
    let presentation = clip.text_presentation()?;
    let mut style = presentation.style_at(clip.local_time(at));
    style.room.overflow = Overflow::Free;
    // Каждое слово на своей строке. Длина текста прежняя: слова со своим видом остаются на местах.
    let words = text.replace(' ', "\n");
    let letters = letters_of(&words, presentation, &style, frame);
    letters.bounds.map(|bounds| bounds.width())
}

/// Во сколько раз ужмутся слова `text` на месте титра `clip`. Единица — помещаются как есть.
pub(crate) fn squeeze_of(text: &str, clip: &Clip, frame: FrameSize) -> f32 {
    let Some(presentation) = clip.text_presentation() else {
        return 1.0;
    };
    let style = presentation.style_at(Time::ZERO);
    letters_of(text, presentation, &style, frame).scale
}

fn measured(
    clip: &Clip,
    at: Time,
    frame: FrameSize,
    pick: impl Fn(&Letters) -> Option<Rect>,
) -> Option<LaidArea> {
    let ClipContent::Text { text } = clip.content() else {
        return None;
    };
    let presentation = clip.text_presentation()?;
    let style = presentation.style_at(clip.local_time(at));
    let letters = letters_of(text, presentation, &style, frame);
    let bounds = pick(&letters)?;
    let [left, top] = letters.origin;
    let middle = |from: f32, to: f32| (from + to) / 2.0;
    // Полосу набора движок ставит от угла кадра.
    let half = MaskVector::new(frame.width() as f32, frame.height() as f32).times(0.5);
    let origin = MaskVector::new(left as f32, top as f32).minus(half);
    let center = MaskVector::new(
        middle(bounds.left, bounds.right),
        middle(bounds.top, bounds.bottom),
    );
    Some(LaidArea {
        center: origin.plus(center),
        size: MaskVector::new(bounds.right - bounds.left, bounds.bottom - bounds.top),
    })
}

/// На сколько правка вида `edit` сдвинет середину букв, если клип останется, где стоит. Субтитры стоят у
/// нижнего края кадра, и правка обязана двигать их сама.
pub(crate) fn letters_shift(clip: &Clip, at: Time, frame: FrameSize, edit: TextEdit) -> MaskVector {
    let (ClipContent::Text { text }, Some(before)) = (clip.content(), clip.text_presentation())
    else {
        return MaskVector::ZERO;
    };
    let (mut words, mut after) = (text.clone(), before.clone());
    if clip.is_caption() || after.edit(&mut words, edit).is_err() {
        return MaskVector::ZERO;
    }
    let middle = |text: &str, presentation: &TextPresentation| {
        let style = presentation.style_at(clip.local_time(at));
        let (set, [left, top]) = letters_on_frame(text, presentation, &style, frame);
        let bounds = set.bounds()?;
        Some(MaskVector::new(
            left as f32 + (bounds.left + bounds.right) / 2.0,
            top as f32 + (bounds.top + bounds.bottom) / 2.0,
        ))
    };
    match (middle(text, before), middle(&words, &after)) {
        (Some(before), Some(after)) => after.minus(before),
        // Букв нет: двигать нечего.
        _ => MaskVector::ZERO,
    }
}

/// Титр, каким он выглядит со стилем `style`, без движения.
fn still_content(text: &str, presentation: &TextPresentation, style: &TextStyle) -> TextContent {
    TextContent {
        text: text.to_owned(),
        font: engine_font(&style.format.font),
        parts: engine_parts(presentation.parts(), style),
        alignment: match style.format.alignment {
            text::TextAlignment::Left => TextAlignment::Left,
            text::TextAlignment::Center => TextAlignment::Center,
            text::TextAlignment::Right => TextAlignment::Right,
        },
        placement: match presentation.kind() {
            text::TextKind::Title => TextPlacement::Held(style.held_spot().share().map(f64::from)),
            text::TextKind::Subtitle { .. } => TextPlacement::Bottom,
        },
        look: TextLooks::Constant(engine_look(style)),
        motion: None,
        word_starts: Vec::new(),
        // Меряют и рисуют одинаково: у бегущего числа все цифры одной ширины.
        digits: if style.counter.enabled {
            Digits::Even
        } else {
            Digits::AsDrawn
        },
        counting: None,
    }
}

fn engine_parts(parts: &text::TextParts, style: &TextStyle) -> Vec<TextPart> {
    let parts = parts.as_slice().iter().map(|part| TextPart {
        range: part.range.clone(),
        font: engine_font(&part.style.font(&style.format.font)),
        size_ratio: part.style.size.map_or(1.0, percent),
        color: part.style.color.map(engine_color),
    });
    parts.collect()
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
        let mut poses = standing_poses(&clip, at.at, count);
        poses.extend(fallen_poses(&clip, to_project_time(at.at)));
        poses
    }

    fn bends_at(&self, at: Moment<'_>, count: &TextCount) -> Option<UnitBends> {
        let clip = self.0.worn_at(at);
        if !clip.is_limp() || !clip.falls_apart() {
            return None;
        }
        let unit = fallen_unit(&clip)?;
        let limp = clip.limp_at(to_project_time(at.at))?;
        let mut meshes = vec![None; count.of(unit)];
        for piece in limp.pieces {
            if let Some(slot) = meshes.get_mut(piece.part) {
                *slot = Some(Arc::new(mesh_of(piece)));
            }
        }
        Some(UnitBends { unit, meshes })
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

/// Куда физика увела каждую букву или слово. `None` — титр ещё не отпустили или расчёта нет.
fn fallen_poses(clip: &PlaybackClip, at: Time) -> Option<UnitPoses> {
    let unit = fallen_unit(clip)?;
    let still = TextPose {
        offset: [0.0; 2],
        scale: 1.0,
        stretch: 1.0,
        about: Some([0.0; 2]),
        rotation_degrees: 0.0,
        blur: 0.0,
        opacity: 1.0,
    };
    let rides = clip.fallen_pieces_at(at)?.into_iter();
    let poses = rides.map(|ride| {
        ride.map_or(still, |ride| {
            let moved = ride.place.minus(ride.start);
            TextPose {
                offset: [f64::from(moved.x), f64::from(moved.y)],
                about: Some([f64::from(ride.start.x), f64::from(ride.start.y)]),
                rotation_degrees: f64::from(ride.turn),
                ..still
            }
        })
    });
    Some(UnitPoses {
        unit,
        poses: poses.collect(),
    })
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

fn engine_font(font: &text::TextFont) -> TextFont {
    TextFont {
        family: font.family.clone(),
        weight: font.weight,
        italic: font.italic,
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

/// Доли кадра и кегля вместо процентов.
fn engine_room(room: text::TextRoom) -> TextRoom {
    let width = percent(room.longest);
    match room.overflow {
        Overflow::Wrap => TextRoom::Wrap { width },
        Overflow::Shrink => TextRoom::Shrink {
            width,
            least: percent(room.smallest),
            lines: room.most_lines.round() as usize,
        },
        Overflow::Free => TextRoom::Free,
    }
}

fn engine_look(style: &TextStyle) -> TextLook {
    let (format, look) = (&style.format, &style.look);
    let size = f64::from(format.size);
    let share = |value: f32| percent(value) * size;
    let color = |layer| engine_color(look.ink(TextInk::Layer(layer)));
    TextLook {
        size,
        room: engine_room(style.room),
        letter_spacing: percent(format.letter_spacing),
        line_spacing: percent(format.line_spacing),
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
