//! Перевод фигур документа в язык движка.
use super::{parts::engine_sketch, plan::track::PlaybackClip, timeline::to_project_time};
use crate::model::{
    mask::MaskVector,
    motion::Sketch,
    shape::{Shape, ShapeFill, ShapeForm, ShapeKind, ShapeLineInk},
    time::Time,
};
use media_engine::{
    time::MediaTime,
    timeline::{
        GradientCourse, LineInk, ShapeContent, ShapeInk, ShapeLine, ShapeLook, ShapeSource, faded,
    },
};
use std::sync::Arc;

/// Мельче этого масштаба линия больше не толстеет навстречу: иначе у исчезающей фигуры она заняла
/// бы весь кадр.
const SMALLEST_SCALE: f32 = 1.0;

pub(super) fn shape_content(shape: &Shape, clip: &PlaybackClip) -> ShapeContent {
    // Линия держит толщину на экране, поэтому зависит и от масштаба клипа.
    // А плашка по тексту — от титров.
    let is_tied = shape.ties().iter().any(Option::is_some) || !shape.wraps().is_empty();
    if shape.changes_over_time() || clip.scale_moves() || is_tied || clip.motions().draws() {
        return ShapeContent::Animated(Arc::new(MovingShape(clip.clone())));
    }
    let start = clip.timeline().start();
    ShapeContent::Constant(Box::new(look(shape, clip, start)))
}

/// Отвечает движку, как выглядит фигура. Ключи и связи считает модель.
#[derive(Debug)]
struct MovingShape(PlaybackClip);

impl ShapeSource for MovingShape {
    fn look_at(&self, at: MediaTime) -> ShapeLook {
        let at = to_project_time(at);
        match self.0.shape() {
            Some(shape) => look(shape, &self.0, at),
            // Источник создаётся только для клипа с фигурой, и сменить её в копии некому.
            None => look(&Shape::new(ShapeKind::Rectangle), &self.0, at),
        }
    }
}

fn look(shape: &Shape, clip: &PlaybackClip, at: Time) -> ShapeLook {
    let local = clip.local_time(at);
    let held = clip.held_ends_at(at);
    let ShapeForm {
        figure,
        area,
        fill,
        outline,
    } = shape.form_at(local, clip.style().pivot, held.shifts);
    let area = clip.fitted_area_at(at).unwrap_or(area);
    let style = clip.evaluated_style_at(at);
    let grown = [style.scale_x(), style.scale_y()]
        .map(|percent| f64::from(percent.max(SMALLEST_SCALE)) / 100.0);
    let line = outline.map(|outline| {
        let stretch = if outline.scales { [1.0; 2] } else { grown };
        let line = ShapeLine {
            stretch,
            ..outline.line
        };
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
    let sides = |place: MaskVector| [f64::from(place.x), f64::from(place.y)];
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
