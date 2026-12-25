//! Перевод фигур документа в язык движка.
use super::{plan::track::PlaybackClip, timeline::to_project_time};
use crate::model::shape::{Shape, ShapeFill, ShapeForm};
use media_engine::{
    time::MediaTime,
    timeline::{GradientCourse, ShapeContent, ShapeInk, ShapeLine, ShapeLook, ShapeSource},
};
use std::sync::Arc;

/// Мельче этого масштаба линия больше не толстеет навстречу: иначе у исчезающей фигуры она заняла
/// бы весь кадр.
const SMALLEST_SCALE: f32 = 1.0;

pub(super) fn shape_content(shape: &Shape, clip: &PlaybackClip) -> ShapeContent {
    // Линия держит толщину на экране, поэтому зависит и от масштаба клипа.
    if shape.changes_over_time() || clip.scale_moves() {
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
            None => look(
                &Shape::new(crate::model::shape::ShapeKind::Rectangle),
                &self.0,
                at,
            ),
        }
    }
}

fn look(shape: &Shape, clip: &PlaybackClip, at: crate::model::time::Time) -> ShapeLook {
    let local = clip.local_time(at);
    let shift = shape.shift_at(local, clip.style().pivot);
    let ShapeForm {
        figure,
        size,
        fill,
        outline,
    } = shape.form_at(local);
    let line = outline.map(|outline| {
        let style = clip.evaluated_style_at(at);
        let grown = |percent: f32| f64::from(percent.max(SMALLEST_SCALE)) / 100.0;
        let stretch = if outline.scales {
            [1.0; 2]
        } else {
            [grown(style.scale_x()), grown(style.scale_y())]
        };
        let line = ShapeLine {
            width: f64::from(outline.width),
            side: outline.side,
            join: outline.join,
            stretch,
        };
        (line, outline.color)
    });
    let straight = |colors, angle| ShapeInk::Gradient {
        colors,
        course: GradientCourse::Straight,
        angle_degrees: f64::from(angle),
    };
    ShapeLook {
        figure,
        size: [f64::from(size.x), f64::from(size.y)],
        shift: [f64::from(shift.x), f64::from(shift.y)],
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
    }
}

#[cfg(test)]
#[path = "shapes_tests.rs"]
mod tests;
