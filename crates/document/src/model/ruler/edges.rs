//! Края фигуры: где они проходят вместе с обводкой. По ним меряют место, стукаются тела и встают копии.
use super::fit::shape_area;
use crate::model::{
    clip_style::ClipStyle,
    mask::MaskVector,
    project::{Clip, ClipSights, LaidArea},
    shape::ShapeOutline,
    time::Time,
};
use figures::Line;

/// Мельче этого масштаба линия больше не толстеет навстречу: иначе у исчезающей фигуры она заняла
/// бы весь кадр.
const SMALLEST_SCALE: f32 = 1.0;

/// Во сколько раз клип увеличен по обеим осям.
pub fn size_on_screen(style: &ClipStyle) -> [f64; 2] {
    [style.scale_x(), style.scale_y()].map(|percent| f64::from(percent.max(SMALLEST_SCALE)) / 100.0)
}

/// Линия с той толщиной, какой она станет на экране у клипа, увеличенного в `grown` раз.
pub fn line_on_screen(outline: &ShapeOutline, grown: [f64; 2]) -> Line {
    Line {
        stretch: if outline.scales { [1.0; 2] } else { grown },
        ..outline.line
    }
}

pub fn plain_sides(place: MaskVector) -> [f64; 2] {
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
    let grown = size_on_screen(&clip.evaluated_style_at(at));
    let line = form.outline.as_ref().map(|outline| Line {
        drawn: [0.0, 1.0],
        dashes: None,
        ..line_on_screen(outline, grown)
    });
    let canvas = figures::Canvas {
        center: plain_sides(area.center),
        scale: 1.0,
    };
    let traced = figures::trace(&form.figure, plain_sides(area.size), line.as_ref(), canvas);
    let body = form.fill.is_some().then_some(traced.fill.0);
    let segments = body.into_iter().flatten().chain(traced.line.0);
    segments
        .flat_map(|[x0, y0, x1, y1]| [MaskVector::new(x0, y0), MaskVector::new(x1, y1)])
        .collect()
}

/// Край фигуры вместе с её обводкой: кольца от середины клипа. Недорисованная линия и пунктир — целиком. `None` —
/// клип показывает не фигуру.
pub fn silhouette_of(clip: &Clip, at: Time, sights: &ClipSights) -> Option<Vec<Vec<[f32; 2]>>> {
    let area = shape_area(clip, at, sights)?;
    let shape = clip.shape()?;
    let shifts = clip.held_ends_at(at, sights).shifts;
    let form = shape.form_at(clip.local_time(at), clip.style().pivot, &shifts);
    let grown = size_on_screen(&clip.evaluated_style_at(at));
    let line = form.outline.as_ref().map(|outline| Line {
        drawn: [0.0, 1.0],
        dashes: None,
        ..line_on_screen(outline, grown)
    });
    let canvas = figures::Canvas {
        center: plain_sides(area.center),
        scale: 1.0,
    };
    let traced = figures::trace(&form.figure, plain_sides(area.size), line.as_ref(), canvas);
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
        center: plain_sides(area.center),
        scale: 1.0,
    };
    figures::trace(&form.figure, plain_sides(area.size), None, canvas)
        .fill
        .0
}
