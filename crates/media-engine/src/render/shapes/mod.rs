//! Фигуры: видеокарта рисует их прямо по краям, поэтому они чёткие в любом размере.
//!
//! Два прохода. Первый складывает по точкам, какую долю каждой занимает заливка и какую обводка:
//! каждый отрезок края прибавляет или вычитает площадь справа от себя, и в сумме выходит точная
//! доля без лесенок. Второй по этим долям красит.
mod outlines;
#[cfg(test)]
mod tests;

use super::{
    passes::{self, Inputs, ListRequest, Passes, Shader, TRANSPARENT},
    rope,
};
use crate::{
    error::Result,
    timeline::{BentLine, GradientCourse, LineInk, LineSide, PixelSize, ShapeInk, ShapeLook},
};
use figures::Canvas;
use gpu::{Draw, Graph, Image, Load};
pub(super) use outlines::OutlineCache;
use outlines::Strokes;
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
    (passes, outlines): (&mut Passes, &mut OutlineCache),
    graph: &mut Graph,
    (look, bent): (&ShapeLook, Option<&BentLine>),
    (size, pixels_per_unit): (PixelSize, f64),
) -> Result<Image> {
    let target = passes::canvas(graph, size);
    let middle = [size.width, size.height].map(|side| f64::from(side) / 2.0);
    let center = [0, 1].map(|axis| middle[axis] + look.shift[axis] * pixels_per_unit);
    let place = Canvas {
        center,
        scale: pixels_per_unit,
    };
    let covers = match bent {
        Some(bent) => {
            // Узелки стоят от середины клипа, а не от середины фигуры.
            let canvas = Canvas {
                center: middle,
                ..place
            };
            roped((&mut *passes, &mut *graph), look, bent, (size, canvas))?
        }
        None => outlined((passes, outlines), graph, look, (size, place))?,
    };
    let Some([cover, course]) = covers else {
        graph.clear(target, TRANSPARENT);
        return Ok(target);
    };
    let ink = ink(look, center, pixels_per_unit);
    passes.add_inputs(
        graph,
        Inputs {
            label: "Shape",
            shader: Shader::ShapePaint,
            target,
            images: vec![cover, course],
            parameters: bytemuck::bytes_of(&ink),
            bands: Draw::WHOLE,
            places: Vec::new(),
        },
    )?;
    Ok(target)
}

/// Доли точек и доля пройденного пути. Одноцветной линии её путь не нужен, но место под картинку в шейдере есть всегда.
type Covers = Option<[Image; 2]>;

/// Линия, ход которой посчитала физика.
fn roped(
    (passes, graph): (&mut Passes, &mut Graph),
    look: &ShapeLook,
    bent: &BentLine,
    raster: (PixelSize, Canvas),
) -> Result<Covers> {
    let Some((line, ink)) = look.line.as_ref().filter(|(line, _)| line.width > 0.0) else {
        return Ok(None);
    };
    let laid = rope::lay(passes, graph, bent, line)?;
    let cover = laid.draw((passes, graph), Shader::RopeCover, line, raster)?;
    let course = match ink {
        LineInk::Flat(_) => cover,
        LineInk::Along(_) => laid.draw((passes, graph), Shader::RopeCourse, line, raster)?,
    };
    Ok(Some([cover, course]))
}

fn outlined(
    (passes, outlines): (&mut Passes, &mut OutlineCache),
    graph: &mut Graph,
    look: &ShapeLook,
    (size, place): (PixelSize, Canvas),
) -> Result<Covers> {
    let outline = outlines.outline(look, size, place);
    let Some(edges) = &outline.edges else {
        return Ok(None);
    };
    let mut stroke = |label, shader, strokes: &Strokes| {
        let target = passes::canvas(graph, size);
        let request = ListRequest {
            label,
            shader,
            target,
            load: Load::Clear(TRANSPARENT),
            inputs: Vec::new(),
            count: strokes.count,
            places: Vec::new(),
            parameters: strokes.parameters.clone(),
        };
        passes.add_list(graph, request).map(|()| target)
    };
    let cover = stroke("Shape cover", Shader::ShapeCover, edges)?;
    let course = outline.course.as_ref();
    let course = course
        .map(|steps| stroke("Shape course", Shader::ShapeCourse, steps))
        .transpose()?;
    Ok(Some([cover, course.unwrap_or(cover)]))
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
