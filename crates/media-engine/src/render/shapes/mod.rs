//! Фигуры: видеокарта рисует их прямо по краям, поэтому они чёткие в любом размере.
//!
//! Два прохода. Первый складывает по точкам, какую долю каждой занимает заливка и какую обводка:
//! каждый отрезок края прибавляет или вычитает площадь справа от себя, и в сумме выходит точная
//! доля без лесенок. Второй по этим долям красит.
#[cfg(test)]
mod tests;

use super::passes::{self, Inputs, ListRequest, Passes, Shader, TRANSPARENT};
use crate::{
    error::Result,
    timeline::{GradientCourse, LineInk, LineSide, PixelSize, ShapeInk, ShapeLook},
};
use figures::Canvas;
use gpu::{Draw, Graph, Image, Load};
use property::Gradient;

/// Чем занята часть цели: заливка пишет в красный, обводка в зелёный.
const FILL: f32 = 0.0;
const LINE: f32 = 1.0;

/// Отрезок края. Поля те же, что у `Edge` в `shape_cover.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Edge {
    ends: [f32; 4],
    /// Правый край области, до которого отрезок закрашивает; чья это область.
    reach: [f32; 4],
}

/// Кусок линии. Поля те же, что у `Step` в `shape_course.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Step {
    ends: [f32; 4],
    /// Доля линии в начале и в конце, ширина полосы в каждую сторону.
    course: [f32; 4],
}

/// Поля те же, что у `Ink` в `shape_paint.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Ink {
    /// Середина фигуры и её стороны, в пикселях картинки.
    area: [f32; 4],
    /// Вид заливки, число цветов, направление градиента.
    fill: [f32; 4],
    /// Лежит ли обводка на заливке; число её цветов.
    line: [f32; 4],
    /// Сначала цвета заливки, за ними цвета линии.
    colors: [[f32; 4]; 2 * Gradient::MOST_STOPS],
    /// Места цветов: по одному в первом числе.
    places: [[f32; 4]; 2 * Gradient::MOST_STOPS],
}

impl Ink {
    /// Кладёт цвета градиента в список, начиная с места `first`.
    fn put(&mut self, colors: &Gradient, first: usize) {
        for (index, stop) in colors.stops().iter().enumerate() {
            self.colors[first + index] = stop.color;
            self.places[first + index][0] = stop.at;
        }
    }
}

const EMPTY: f32 = 0.0;
const STRAIGHT: f32 = 1.0;
const ROUND: f32 = 2.0;

/// Картинка фигуры размером `size`; в единице проекта `pixels_per_unit` её пикселей.
pub(super) fn picture(
    passes: &mut Passes,
    graph: &mut Graph,
    look: &ShapeLook,
    (size, pixels_per_unit): (PixelSize, f64),
) -> Result<Image> {
    let target = passes::canvas(graph, size);
    let middle = [size.width, size.height].map(|side| f64::from(side) / 2.0);
    let center = [0, 1].map(|axis| middle[axis] + look.shift[axis] * pixels_per_unit);
    let place = Canvas {
        center,
        scale: pixels_per_unit,
    };
    let line = look.line.as_ref().map(|(line, _)| line);
    let traced = figures::trace(&look.figure, look.size, line, place);
    let Some([_, _, right, _]) = traced.bounds() else {
        graph.clear(target, TRANSPARENT);
        return Ok(target);
    };
    let edges = |list: &figures::Edges, kind| -> Vec<Edge> {
        let segments = list.0.iter();
        segments
            .map(|ends| Edge {
                ends: *ends,
                reach: [right, kind, 0.0, 0.0],
            })
            .collect()
    };
    let mut list = Vec::new();
    if look.fill.is_some() {
        list = edges(&traced.fill, FILL);
    }
    list.extend(edges(&traced.line, LINE));
    let cover = passes::canvas(graph, size);
    let sizes = [size.width as f32, size.height as f32, 0.0, 0.0];
    let mut parameters = bytemuck::bytes_of(&sizes).to_vec();
    parameters.extend_from_slice(bytemuck::cast_slice(&list));
    passes.add_list(
        graph,
        ListRequest {
            label: "Shape cover",
            shader: Shader::ShapeCover,
            target: cover,
            load: Load::Clear(TRANSPARENT),
            input: None,
            count: list.len(),
            parameters,
        },
    )?;
    let course = course(passes, graph, look, (size, place))?;
    let ink = ink(look, center, pixels_per_unit);
    passes.add_inputs(
        graph,
        Inputs {
            label: "Shape",
            shader: Shader::ShapePaint,
            target,
            // Одноцветной линии её путь не нужен, но место под картинку в шейдере есть всегда.
            images: vec![cover, course.unwrap_or(cover)],
            parameters: bytemuck::bytes_of(&ink),
            bands: Draw::WHOLE,
        },
    )?;
    Ok(target)
}

/// Какая доля линии пройдена в каждой точке рядом с ней. `None` — цвет вдоль неё не меняется.
fn course(
    passes: &mut Passes,
    graph: &mut Graph,
    look: &ShapeLook,
    (size, place): (PixelSize, Canvas),
) -> Result<Option<Image>> {
    let Some((line, LineInk::Along(_))) = &look.line else {
        return Ok(None);
    };
    let steps = figures::steps(&look.figure, look.size, line, place);
    let list: Vec<Step> = steps
        .iter()
        .map(|step| Step {
            ends: [step.from[0], step.from[1], step.to[0], step.to[1]].map(|side| side as f32),
            course: [
                step.shares[0] as f32,
                step.shares[1] as f32,
                step.half_width as f32,
                0.0,
            ],
        })
        .collect();
    let target = passes::canvas(graph, size);
    let sizes = [size.width as f32, size.height as f32, 0.0, 0.0];
    let mut parameters = bytemuck::bytes_of(&sizes).to_vec();
    parameters.extend_from_slice(bytemuck::cast_slice(&list));
    passes.add_list(
        graph,
        ListRequest {
            label: "Shape course",
            shader: Shader::ShapeCourse,
            target,
            load: Load::Clear(TRANSPARENT),
            input: None,
            count: list.len(),
            parameters,
        },
    )?;
    Ok(Some(target))
}

fn ink(look: &ShapeLook, center: [f64; 2], pixels_per_unit: f64) -> Ink {
    let mut ink = Ink {
        area: [
            center[0] as f32,
            center[1] as f32,
            (look.size[0] * pixels_per_unit) as f32,
            (look.size[1] * pixels_per_unit) as f32,
        ],
        fill: [EMPTY, 0.0, 0.0, 0.0],
        line: [0.0; 4],
        colors: [[0.0; 4]; 2 * Gradient::MOST_STOPS],
        places: [[0.0; 4]; 2 * Gradient::MOST_STOPS],
    };
    match &look.fill {
        Some(ShapeInk::Flat(color)) => {
            ink.fill = [STRAIGHT, 1.0, 1.0, 0.0];
            ink.colors[0] = *color;
        }
        Some(ShapeInk::Gradient {
            colors,
            course,
            angle_degrees,
        }) => {
            let (sin, cos) = (angle_degrees.to_radians() as f32).sin_cos();
            let course = match course {
                GradientCourse::Straight => STRAIGHT,
                GradientCourse::Round => ROUND,
            };
            ink.fill = [course, colors.stops().len() as f32, cos, sin];
            ink.put(colors, 0);
        }
        None => {}
    }
    if let Some((line, paint)) = &look.line {
        // Наружная обводка заливки не касается: на стыке они делят точку, а не лежат друг на друге.
        ink.line[0] = f32::from(u8::from(line.side != LineSide::Outside));
        match paint {
            LineInk::Flat(color) => ink.colors[Gradient::MOST_STOPS] = *color,
            LineInk::Along(colors) => {
                ink.line[1] = colors.stops().len() as f32;
                ink.put(colors, Gradient::MOST_STOPS);
            }
        }
    }
    ink
}
