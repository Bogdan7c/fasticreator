//! Картинка клипа, повторённая много раз, ложится на пустой холст одной командой.
//!
//! Готовый холст дальше идёт как обычный слой: режим наложения, общая маска, накидка и смаз о копиях не
//! знают.
use super::{
    FrameRenderer,
    geometry::{Extent, clip_rows, crop_window},
    passes::{CopiesRequest, canvas},
    pins::Rubber,
};
use crate::{
    error::{EngineError, Result},
    timeline::{
        Arrangement, CopiesLook, CopyFormula, CopyFormulas, CopyLane, CopyLook, Pinned, PixelSize,
        VisualStyle,
    },
};
use formula::wgsl::OtherMoments;
use gpu::{Graph, Image};
use std::{num::NonZeroU32, sync::Arc};

/// Столько точек холста видеокарта закрашивает копиями за одну отправку. Это доли её предела: занять её
/// надолго — значит остановить весь экран.
const PIXELS_IN_A_BAND: f64 = 2.0e8;

/// Поля те же, что у `Copies` в `copies.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    onto: [[f32; 4]; 3],
    visible: [f32; 4],
    sides: [f32; 4],
    arranged: [f32; 4],
    course: [f32; 4],
    offsets: [f32; 4],
    each: [f32; 4],
    next: [f32; 4],
    scatter: [f32; 4],
    scatter_offset: [f32; 4],
}

/// Картинка клипа, которой осталось занять свои места на холсте.
#[derive(Clone, Copy)]
pub(super) struct Finished<'a> {
    pub(super) picture: Image,
    /// Своя маска; у картинки на булавках она уже внутри неё.
    pub(super) mask: Option<Image>,
    pub(super) rubber: Option<&'a Rubber>,
    pub(super) extent: Extent,
    /// Точек картинки на пиксель проекта.
    pub(super) pixels_per_unit: f64,
}

impl FrameRenderer {
    /// Пустой холст, на котором лежит только этот клип: согнутый булавками, повторённый копиями или и то
    /// и другое. Непрозрачность самого клипа сюда не входит.
    pub(super) fn on_own_canvas(
        &mut self,
        graph: &mut Graph,
        finished: Finished<'_>,
        style: &VisualStyle,
        (pinned, copies): (Option<&Pinned>, Option<&CopiesLook>),
        sizes: (PixelSize, PixelSize),
    ) -> Result<Image> {
        let bending = finished.rubber.zip(pinned);
        let Some(copies) = copies else {
            return match bending {
                Some((rubber, pinned)) => self.bent(graph, rubber, style, pinned, sizes),
                None => self.copied(graph, finished, style, &single(), sizes),
            };
        };
        let Some((rubber, pinned)) = bending else {
            return self.copied(graph, finished, style, copies, sizes);
        };
        // Сначала гнётся одна картинка, потом её повторяют. Согнутая выходит за прежний край.
        let (room, size) = finished.room_to_bend();
        let alone = VisualStyle {
            crop: style.crop,
            ..VisualStyle::default()
        };
        let bent = Finished {
            picture: self.bent(graph, rubber, &alone, pinned, (room, size))?,
            mask: None,
            rubber: None,
            extent: Extent::drawn([f64::from(room.width), f64::from(room.height)]),
            ..finished
        };
        let uncropped = VisualStyle {
            crop: VisualStyle::default().crop,
            ..*style
        };
        self.copied(graph, bent, &uncropped, copies, sizes)
    }

    fn copied(
        &mut self,
        graph: &mut Graph,
        finished: Finished<'_>,
        style: &VisualStyle,
        copies: &CopiesLook,
        (project, output): (PixelSize, PixelSize),
    ) -> Result<Image> {
        let target = canvas(graph, output);
        let parameters = Parameters::of(&finished, style, copies, project);
        let told = Told::by(&copies.formulas)?;
        let numbers = bytemuck::cast_slice(&told.numbers);
        let request = CopiesRequest {
            target,
            picture: finished.picture,
            mask: finished.mask,
            parameters: [bytemuck::bytes_of(&parameters), numbers].concat(),
            each: told.functions,
            count: copies.count(),
            bands: bands(&finished, style, copies, (project, output)),
        };
        self.passes.add_copies(graph, request)?;
        Ok(target)
    }
}

/// Ручки «у каждой копии» на языке шейдера и числа, которые им нужны.
struct Told {
    functions: String,
    /// Описания движений и входы стоят раньше самих записей: их места не зависят от длины клипа, и текст
    /// шейдера от кадра к кадру не меняется.
    numbers: Vec<[f32; 4]>,
}

/// Одна из таких ручек: имя, вид ответа, часть ответа формулы и число, если формулы нет.
struct EachKnob<'a> {
    name: &'static str,
    kind: &'static str,
    answer: &'static str,
    plain: &'static str,
    formula: &'a Option<CopyFormula>,
}

impl Told {
    fn by(formulas: &CopyFormulas) -> Result<Self> {
        let number = |name, plain, formula| EachKnob {
            name,
            kind: "f32",
            answer: "answer[0]",
            plain,
            formula,
        };
        let knobs = [
            EachKnob {
                name: "offset",
                kind: "vec2f",
                answer: "vec2f(answer[0], answer[1])",
                plain: "copies.offsets.xy",
                formula: &formulas.offset,
            },
            number("turn", "copies.each.x", &formulas.turn),
            number("size", "copies.each.y", &formulas.size),
            number("opacity", "copies.each.z", &formulas.opacity),
        ];
        let mut functions = String::new();
        let mut heads: Vec<[f32; 4]> = Vec::new();
        let mut records = Vec::new();
        for knob in &knobs {
            let EachKnob {
                name,
                kind,
                answer,
                plain,
                ..
            } = knob;
            let Some(told) = knob.formula else {
                functions +=
                    &format!("fn each_{name}(index: f32) -> {kind} {{ return {plain}; }}\n");
                continue;
            };
            let courses_at = heads.len() * 4;
            for course in &told.courses {
                // Место записей станет известно, когда опишут все движения.
                records.push((heads.len(), Arc::clone(&course.samples)));
                let last = course.samples.len().saturating_sub(1);
                heads.push([course.from, course.step, last as f32, 0.0]);
            }
            let lanes_at = heads.len() * 4;
            let same = told.lanes.iter().map(|lane| match lane {
                CopyLane::Same(number) => *number,
                CopyLane::Index | CopyLane::Count => 0.0,
            });
            heads.extend(packed(same));
            let inputs = told
                .lanes
                .iter()
                .enumerate()
                .map(|(place, lane)| match lane {
                    CopyLane::Index => "index".to_owned(),
                    CopyLane::Count => "copies.arranged.y".to_owned(),
                    CopyLane::Same(_) => format!("number_at({}u)", lanes_at + place),
                });
            let inputs: Vec<String> = inputs.collect();
            let moved = format!("{name}_moved");
            let formula = told
                .formula
                .wgsl(&format!("{name}_formula"), OtherMoments::ReadBy(&moved))
                .map_err(|error| EngineError::InvalidRequest(format!("формула копий: {error}")))?;
            let [least, most] = told.limits;
            functions += &format!(
                "fn {moved}(place: u32, seconds: f32) -> f32 {{
    return course_at({courses_at}u + place * 4u, seconds);
}}
{formula}
fn each_{name}(index: f32) -> {kind} {{
    let answer = {name}_formula({});
    return clamp({answer}, {kind}({least:?}), {kind}({most:?})) * {:?};
}}
",
                inputs.join(", "),
                told.unit,
            );
        }
        let mut numbers = heads;
        for (head, samples) in records {
            numbers[head][3] = (numbers.len() * 4) as f32;
            numbers.extend(packed(samples.iter().copied()));
        }
        if numbers.is_empty() {
            // Список в буфере не бывает пустым.
            numbers.push([0.0; 4]);
        }
        Ok(Self { functions, numbers })
    }
}

/// Числа по четыре: так они лежат в буфере.
fn packed(numbers: impl Iterator<Item = f32>) -> Vec<[f32; 4]> {
    let numbers: Vec<f32> = numbers.collect();
    let fours = numbers.chunks(4).map(|part| {
        let mut four = [0.0; 4];
        four[..part.len()].copy_from_slice(part);
        four
    });
    fours.collect()
}

/// Одна копия на своём месте: просто картинка клипа.
fn single() -> CopiesLook {
    CopiesLook {
        count: 1,
        arrangement: Arrangement::Grid {
            columns: 1,
            spacing: [0.0; 2],
        },
        each: CopyLook::PLAIN,
        next: CopyLook::PLAIN,
        scatter: Default::default(),
        formulas: Default::default(),
    }
}

/// На сколько частей разрезать холст, чтобы одна отправка не заняла видеокарту надолго. Оценка сверху:
/// все копии взяты самыми крупными.
fn bands(
    finished: &Finished<'_>,
    style: &VisualStyle,
    copies: &CopiesLook,
    (project, output): (PixelSize, PixelSize),
) -> NonZeroU32 {
    let on_screen = f64::from(output.width) / f64::from(project.width.max(1));
    let growth = copies.largest() * on_screen;
    let (width, height) = finished.extent.laid();
    let whole = f64::from(output.width) * f64::from(output.height);
    let one = (width * height * style.scale_x * style.scale_y * growth * growth).min(whole);
    let pixels = one * f64::from(copies.count());
    // Больше строк холста частей всё равно не бывает: граф отрежет лишнее.
    let count = (pixels / PIXELS_IN_A_BAND).ceil().clamp(1.0, 8192.0);
    NonZeroU32::new(count as u32).unwrap_or(NonZeroU32::MIN)
}

impl Finished<'_> {
    /// Холст для согнутой картинки: в единицах проекта и в точках.
    fn room_to_bend(&self) -> (PixelSize, PixelSize) {
        /// Дальше этого, в долях своего размера, рука или хвост за край картинки не уходят.
        const ROOM: f64 = 2.0;
        const LARGEST: f64 = 8192.0;
        let (width, height) = self.extent.laid();
        let side = |units: f64| (units * ROOM).ceil().clamp(1.0, LARGEST);
        let units = [side(width), side(height)];
        let fits = (LARGEST / units[0].max(units[1])).min(self.pixels_per_unit);
        let size = |scale: f64| PixelSize {
            width: (units[0] * scale).round().max(1.0) as u32,
            height: (units[1] * scale).round().max(1.0) as u32,
        };
        (size(1.0), size(fits))
    }
}

impl Parameters {
    fn of(
        finished: &Finished<'_>,
        style: &VisualStyle,
        copies: &CopiesLook,
        project: PixelSize,
    ) -> Self {
        let (width, height) = finished.extent.laid();
        let has_mask = f32::from(finished.mask.is_some());
        let count = copies.count();
        let (kind, columns, course) = match copies.arrangement {
            Arrangement::Grid { columns, spacing } => {
                (0.0, columns.max(1), [spacing[0], spacing[1], 0.0, 0.0])
            }
            Arrangement::Circle {
                radius,
                start_degrees,
                arc_degrees,
                turns_along,
            } => {
                let turns = f64::from(u8::from(turns_along));
                (1.0, 1, [radius, start_degrees, arc_degrees, turns])
            }
        };
        let rows = count.div_ceil(columns).max(1);
        let look = |look: &CopyLook| {
            [look.turn_degrees, look.size, look.opacity, 0.0].map(|number| number as f32)
        };
        let scatter = &copies.scatter;
        let [each_x, each_y] = copies.each.offset;
        let [next_x, next_y] = copies.next.offset;
        Self {
            onto: clip_rows(style, project),
            visible: crop_window(style, finished.extent).map(|edge| edge as f32),
            sides: [width as f32, height as f32, has_mask, scatter.seed],
            arranged: [kind, count as f32, columns as f32, rows as f32],
            course: course.map(|number| number as f32),
            offsets: [each_x, each_y, next_x, next_y].map(|number| number as f32),
            each: look(&copies.each),
            next: look(&copies.next),
            scatter: [scatter.turn_degrees, scatter.size, scatter.opacity, 0.0]
                .map(|number| number as f32),
            scatter_offset: [scatter.offset[0], scatter.offset[1], 0.0, 0.0]
                .map(|number| number as f32),
        }
    }
}

#[cfg(test)]
#[path = "copies_tests.rs"]
mod tests;
