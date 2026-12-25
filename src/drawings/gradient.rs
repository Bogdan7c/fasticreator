//! Градиент файла идёт из точки в точку, а у фигуры — от края до края под углом. Чтобы цвета остались
//! на своих местах, доли пересчитываются, а то, что вышло за край фигуры, обрезается.
use property::{Gradient, GradientStop};
use svg_picture::Course;

/// Градиент в ручках фигуры.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Laid {
    pub(super) colors: Gradient,
    /// Угол в градусах; `None` — градиент идёт от середины к краям.
    pub(super) angle: Option<f32>,
}

/// Прямоугольник фигуры: середина и стороны, в единицах файла.
#[derive(Debug, Clone, Copy)]
pub(super) struct Frame {
    pub(super) center: [f64; 2],
    pub(super) size: [f64; 2],
}

/// `None` — у градиента нет ни длины, ни двух цветов: это ровный цвет.
pub(super) fn laid(stops: &[svg_picture::Stop], course: &Course, frame: Frame) -> Option<Laid> {
    let (angle, start, step) = match *course {
        Course::Line { from, to } => {
            let along = [to[0] - from[0], to[1] - from[1]];
            let length = along[0].hypot(along[1]);
            if length <= f64::EPSILON {
                return None;
            }
            let toward = along.map(|part| part / length);
            // У фигуры градиент длиной ровно от её первого до последнего угла по ходу.
            let whole = toward[0].abs() * frame.size[0] + toward[1].abs() * frame.size[1];
            if whole <= f64::EPSILON {
                return None;
            }
            let from_middle =
                (from[0] - frame.center[0]) * toward[0] + (from[1] - frame.center[1]) * toward[1];
            let angle = toward[1].atan2(toward[0]).to_degrees() as f32;
            (Some(angle), from_middle / whole + 0.5, length / whole)
        }
        Course::Circle { radius, .. } => {
            let half = (frame.size[0] + frame.size[1]) / 4.0;
            if half <= f64::EPSILON || radius <= f64::EPSILON {
                return None;
            }
            (None, 0.0, radius / half)
        }
    };
    let moved = stops.iter().map(|stop| GradientStop {
        at: (start + f64::from(stop.at) * step) as f32,
        color: stop.color,
    });
    let colors = Gradient::new(within(&moved.collect::<Vec<_>>()))?;
    Some(Laid { colors, angle })
}

/// Те же цвета, но только между краями фигуры. На самих краях стоит то, что было бы там видно.
fn within(stops: &[GradientStop]) -> Vec<GradientStop> {
    let edge = |at: f32| color_at(stops, at).map(|color| GradientStop { at, color });
    let inside = stops.iter().filter(|stop| stop.at > 0.0 && stop.at < 1.0);
    // Крайние два места заняты краями, а лишние цвета внутри прореживаются поровну.
    let inside: Vec<_> = inside.copied().collect();
    let room = Gradient::MOST_STOPS - 2;
    let every = inside.len().div_ceil(room).max(1);
    let inside = inside.into_iter().step_by(every);
    edge(0.0)
        .into_iter()
        .chain(inside)
        .chain(edge(1.0))
        .collect()
}

fn color_at(stops: &[GradientStop], at: f32) -> Option<[f32; 4]> {
    let next = stops.partition_point(|stop| stop.at <= at);
    let before = next.checked_sub(1).and_then(|index| stops.get(index));
    Some(match (before, stops.get(next)) {
        (Some(before), Some(after)) => {
            let share = (at - before.at) / (after.at - before.at).max(f32::EPSILON);
            std::array::from_fn(|part| {
                before.color[part] + (after.color[part] - before.color[part]) * share
            })
        }
        (Some(only), None) | (None, Some(only)) => only.color,
        (None, None) => return None,
    })
}
