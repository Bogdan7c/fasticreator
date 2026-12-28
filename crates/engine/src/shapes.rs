//! Перевод фигур документа в язык движка.
use super::{parts::engine_sketch, plan::track::PlaybackClip, timeline::to_project_time};
use crate::model::{
    mask::MaskVector,
    motion::Sketch,
    project::LaidArea,
    ruler::{line_on_screen, plain_sides, size_on_screen},
    shape::{Shape, ShapeFill, ShapeForm, ShapeKind, ShapeLineInk},
    time::Time,
};
use media_engine::timeline::{
    GradientCourse, LineInk, ShapeContent, ShapeInk, ShapeLook, ShapeSource, faded,
};
use std::sync::Arc;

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
    LaidArea::around(corners).filter(|_| is_known)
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
    let grown = size_on_screen(&clip.evaluated_style_at(at));
    let line = outline.map(|outline| {
        let line = line_on_screen(&outline, grown);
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
        size: plain_sides(area.size),
        shift: plain_sides(area.center),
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
