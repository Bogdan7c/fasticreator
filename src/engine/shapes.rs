//! Перевод фигур документа в язык движка.
use super::{
    fit::shape_area, parts::engine_sketch, plan::track::PlaybackClip, timeline::to_project_time,
};
use crate::model::{
    clip_style::ClipStyle,
    mask::MaskVector,
    motion::Sketch,
    project::{Clip, ClipSights, LaidArea},
    shape::{Shape, ShapeFill, ShapeForm, ShapeKind, ShapeLineInk, ShapeOutline},
    time::Time,
};
use media_engine::timeline::{
    GradientCourse, LineInk, ShapeContent, ShapeInk, ShapeLine, ShapeLook, ShapeSource, faded,
};
use std::sync::Arc;

/// Мельче этого масштаба линия больше не толстеет навстречу: иначе у исчезающей фигуры она заняла
/// бы весь кадр.
const SMALLEST_SCALE: f32 = 1.0;

pub(super) fn shape_content(shape: &Shape, clip: &PlaybackClip) -> ShapeContent {
    // Линия держит толщину на экране, поэтому зависит и от масштаба клипа.
    // А плашка по тексту — от титров.
    let is_tied = shape.ties().iter().any(Option::is_some) || !shape.wraps().is_empty();
    let moves = shape.changes_over_time() || clip.scale_moves() || clip.changes_from_outside();
    // А верёвку и пружину гнёт физика.
    let is_limp = clip.tether().is_some();
    if moves || is_tied || is_limp || clip.motions().draws() {
        return ShapeContent::Animated(Arc::new(MovingShape(clip.clone())));
    }
    let start = clip.timeline().start();
    ShapeContent::Constant(Box::new(look(shape, clip, start)))
}

/// Отвечает движку, как выглядит фигура. Ключи и связи считает модель.
#[derive(Debug)]
struct MovingShape(PlaybackClip);

impl ShapeSource for MovingShape {
    fn look_at(&self, at: media_engine::timeline::Moment<'_>) -> ShapeLook {
        let clip = self.0.worn_at(at);
        let at = to_project_time(at.at);
        match clip.shape() {
            Some(shape) => look(shape, &clip, at),
            // Источник создаётся только для клипа с фигурой, и сменить её в копии некому.
            None => look(&Shape::new(ShapeKind::Rectangle), &clip, at),
        }
    }
}

/// Во сколько раз клип увеличен по обеим осям.
fn growth(style: &ClipStyle) -> [f64; 2] {
    [style.scale_x(), style.scale_y()].map(|percent| f64::from(percent.max(SMALLEST_SCALE)) / 100.0)
}

/// Линия с той толщиной, какой она станет на экране у клипа, увеличенного в `grown` раз.
fn line_of(outline: &ShapeOutline, grown: [f64; 2]) -> ShapeLine {
    ShapeLine {
        stretch: if outline.scales { [1.0; 2] } else { grown },
        ..outline.line
    }
}

fn sides(place: MaskVector) -> [f64; 2] {
    [f64::from(place.x), f64::from(place.y)]
}

/// Точки края фигуры вместе с её обводкой, от середины клипа. Рамка `area` бывает просторнее: лучи
/// звезды до неё не достают. Недорисованная линия и пунктир меряются целиком: место фигуры не
/// зависит от того, на каком кадре его спросили. Пусто — рисовать нечего.
pub(super) fn drawn_edge(
    clip: &Clip,
    at: Time,
    sights: &ClipSights,
    area: LaidArea,
) -> Vec<MaskVector> {
    let Some(shape) = clip.shape() else {
        return Vec::new();
    };
    let shifts = clip.held_ends_at(at, sights).shifts;
    let form = shape.form_at(clip.local_time(at), clip.style().pivot, &shifts);
    let grown = growth(&clip.evaluated_style_at(at));
    let line = form.outline.as_ref().map(|outline| ShapeLine {
        drawn: [0.0, 1.0],
        dashes: None,
        ..line_of(outline, grown)
    });
    let canvas = figures::Canvas {
        center: sides(area.center),
        scale: 1.0,
    };
    let traced = figures::trace(&form.figure, sides(area.size), line.as_ref(), canvas);
    let body = form.fill.is_some().then_some(traced.fill.0);
    let segments = body.into_iter().flatten().chain(traced.line.0);
    segments
        .flat_map(|[x0, y0, x1, y1]| [MaskVector::new(x0, y0), MaskVector::new(x1, y1)])
        .collect()
}

/// Край фигуры вместе с её обводкой: кольца от середины клипа. Недорисованная линия и пунктир — целиком. `None` —
/// клип показывает не фигуру.
pub(super) fn silhouette_of(
    clip: &Clip,
    at: Time,
    sights: &ClipSights,
) -> Option<Vec<Vec<[f32; 2]>>> {
    let area = shape_area(clip, at, sights)?;
    let shape = clip.shape()?;
    let shifts = clip.held_ends_at(at, sights).shifts;
    let form = shape.form_at(clip.local_time(at), clip.style().pivot, &shifts);
    let grown = growth(&clip.evaluated_style_at(at));
    let line = form.outline.as_ref().map(|outline| ShapeLine {
        drawn: [0.0, 1.0],
        dashes: None,
        ..line_of(outline, grown)
    });
    let canvas = figures::Canvas {
        center: sides(area.center),
        scale: 1.0,
    };
    let traced = figures::trace(&form.figure, sides(area.size), line.as_ref(), canvas);
    let fill = if form.fill.is_some() {
        traced.fill
    } else {
        figures::Edges::default()
    };
    Some(figures::silhouette(&fill, &traced.line))
}

/// Сама линия или край фигуры без обводки, отрезками от начала до конца, от середины клипа.
pub(super) fn plain_course(
    clip: &Clip,
    at: Time,
    sights: &ClipSights,
    area: LaidArea,
) -> Vec<[f32; 4]> {
    let Some(shape) = clip.shape() else {
        return Vec::new();
    };
    let (local, shifts) = (clip.local_time(at), clip.held_ends_at(at, sights).shifts);
    let line = shape.course_at(local, &shifts);
    if !line.is_empty() {
        let pairs = line.windows(2);
        return pairs
            .map(|pair| [pair[0].x, pair[0].y, pair[1].x, pair[1].y])
            .collect();
    }
    let form = shape.form_at(local, clip.style().pivot, &shifts);
    let canvas = figures::Canvas {
        center: sides(area.center),
        scale: 1.0,
    };
    figures::trace(&form.figure, sides(area.size), None, canvas)
        .fill
        .0
}

/// Весь кадр в точках клипа.
fn frame_in(clip: &PlaybackClip, at: Time) -> Option<LaidArea> {
    let frame = clip.project_frame();
    let half = MaskVector::new(frame.width() as f32, frame.height() as f32).times(0.5);
    let style = clip.shown_style_at(at);
    let corners = LaidArea {
        center: MaskVector::ZERO,
        size: half.times(2.0),
    }
    .corners();
    let corners = corners.map(|corner| style.untouched(corner));
    let is_known = corners.iter().all(|corner| corner.is_finite());
    LaidArea::around(corners.into_iter()).filter(|_| is_known)
}

fn look(shape: &Shape, clip: &PlaybackClip, at: Time) -> ShapeLook {
    let local = clip.local_time(at);
    let held = clip.held_ends_at(at);
    let ShapeForm {
        figure,
        area,
        fill,
        outline,
    } = shape.form_at(local, clip.style().pivot, &held.shifts);
    let area = clip.fitted_area_at(at).unwrap_or(area);
    // Где пройдёт линия, которую ведёт физика, знает только видеокарта: места ей отдают весь кадр.
    let area = match clip.line_posture_at(at) {
        Some(_) => frame_in(clip, at).unwrap_or(area),
        None => area,
    };
    let grown = growth(&clip.evaluated_style_at(at));
    let line = outline.map(|outline| {
        let line = line_of(&outline, grown);
        let ink = match outline.ink {
            ShapeLineInk::Color([red, green, blue, alpha]) => {
                // Предмет скрылся, и линия гаснет вместе с ним.
                LineInk::Flat([red, green, blue, alpha * held.presence])
            }
            ShapeLineInk::Along(colors) => LineInk::Along(faded(&colors, held.presence)),
        };
        (line, ink)
    });
    let straight = |colors, angle| ShapeInk::Gradient {
        colors,
        course: GradientCourse::Straight,
        angle_degrees: f64::from(angle),
    };
    let whole = ShapeLook {
        figure,
        size: sides(area.size),
        shift: sides(area.center),
        fill: fill.map(|fill| match fill {
            ShapeFill::Color(color) => ShapeInk::Flat(color),
            ShapeFill::Linear { colors, angle } => straight(colors, angle),
            ShapeFill::Radial(colors) => ShapeInk::Gradient {
                colors,
                course: GradientCourse::Round,
                angle_degrees: 0.0,
            },
        }),
        line,
    };
    // Движение Draw: сначала линии, потом заливка.
    let sketch = clip.sketches_at(at, 1).first().copied();
    match sketch.filter(|sketch| *sketch != Sketch::WHOLE) {
        Some(sketch) => whole.sketched(engine_sketch(sketch), grown),
        None => whole,
    }
}

#[cfg(test)]
#[path = "shapes_tests.rs"]
mod tests;
