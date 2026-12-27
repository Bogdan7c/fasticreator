//! Маски клипов и эффектов: список фигур превращается в одну картинку «насколько видно».
//!
//! Тот, кто маску применяет, про фигуры не знает — он получает готовую картинку. Поэтому маску
//! от слежения или нейронной сети можно будет подставить в то же место.
use super::{
    color_mask,
    colour::Picture,
    geometry::{self, MaskSpace},
    object_mask::Objects,
    passes::{MaskRequest, Passes, Shader},
};
use crate::{
    error::Result,
    journal::Lookups,
    timeline::{ContourPoint, Mask, MaskAnchor, MaskOperation, MaskShape, PixelSize},
};
use gpu::{Format, Graph, Image, Purpose, Size, Texture};

/// Хватает точности на широкий мягкий край.
pub(super) const MASK_FORMAT: Format = Format::R16Float;
/// Сколько отрезков контура помещается в шейдер; то же число стоит в `mask.wgsl`.
const MAX_SEGMENTS: usize = 256;
/// Во сколько раз грубая карта контура меньше маски.
const FIELD_STEP: u32 = 8;
/// Гладкому изгибу между двумя точками больше не нужно.
const MAX_CURVE_STEPS: usize = 24;

/// Параметры `mask.wgsl`; порядок полей тот же.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    to_shape: [[f32; 4]; 3],
    shape: [f32; 4],
    edge: [f32; 4],
    mode: [f32; 4],
    presence: [f32; 4],
    segments: [[f32; 4]; MAX_SEGMENTS],
}

/// Где маска ляжет.
pub(super) struct Place<'a> {
    pub(super) space: &'a MaskSpace,
    pub(super) size: PixelSize,
    /// Картинка, у которой берёт цвет маска по цвету. `None` — таким маскам здесь не место.
    pub(super) source: Option<Picture>,
    /// Сколько пикселей маски приходится на пиксель проекта.
    pub(super) pixels_per_unit: f64,
    /// Вырезанные предметы этой картинки.
    pub(super) objects: &'a Objects,
}

/// Всё, от чего зависит картинка маски.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    masks: Vec<Mask>,
    space: MaskSpace,
    size: PixelSize,
}

struct Remembered {
    key: Key,
    /// `None` — маску видели один раз. Готовую картинку храним только со второго: у маски,
    /// которая движется, каждый кадр новый, и запас ей не нужен.
    texture: Option<Texture>,
    used_at: u64,
}

/// Неподвижные маски рисуются один раз.
#[derive(Default)]
pub(super) struct MaskCache {
    remembered: Vec<Remembered>,
    frame: u64,
    /// Прошлый кадр не дорисовался: в запасе могут лежать пустые картинки.
    unfinished: bool,
    /// Сколько масок взято готовыми картинками.
    pub(super) pictures_seen: Lookups,
}

impl MaskCache {
    pub(super) fn begin_frame(&mut self) {
        if self.unfinished {
            self.clear();
        }
        self.unfinished = true;
        self.frame += 1;
    }

    /// Кадр ушёл на видеокарту целиком. Маски, которые ему не понадобились, больше не нужны.
    pub(super) fn finish_frame(&mut self) {
        self.unfinished = false;
        let frame = self.frame;
        self.remembered.retain(|mask| mask.used_at == frame);
    }

    pub(super) fn clear(&mut self) {
        self.remembered.clear();
    }

    /// Картинка масок. `None` — ограничивать нечем.
    pub(super) fn picture(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        masks: &[Mask],
        place: &Place<'_>,
    ) -> Result<Option<Image>> {
        let masks = masks.iter().filter(|mask| limits(mask, place));
        let key = Key {
            masks: masks.cloned().collect(),
            space: *place.space,
            size: place.size,
        };
        if key.masks.is_empty() {
            return Ok(None);
        }
        // Картинка под маской по цвету каждый кадр новая, и предмет каждый кадр другой: запоминать нечего.
        if key.masks.iter().any(Mask::is_live) {
            let target = graph.canvas(key.size.into(), MASK_FORMAT);
            draw(passes, graph, &key, place, target)?;
            return Ok(Some(target));
        }
        let known = self.remembered.iter_mut().find(|mask| mask.key == key);
        let Some(known) = known else {
            self.pictures_seen.miss();
            let target = graph.canvas(place.size.into(), MASK_FORMAT);
            draw(passes, graph, &key, place, target)?;
            self.remembered.push(Remembered {
                key,
                texture: None,
                used_at: self.frame,
            });
            return Ok(Some(target));
        };
        known.used_at = self.frame;
        if let Some(texture) = &known.texture {
            self.pictures_seen.hit();
            return Ok(Some(graph.external(texture)));
        }
        self.pictures_seen.miss();
        let gpu = passes.gpu();
        let texture = gpu.create_texture(Purpose::Table, place.size.into(), MASK_FORMAT)?;
        let target = graph.external(&texture);
        draw(passes, graph, &key, place, target)?;
        known.texture = Some(texture);
        Ok(Some(target))
    }
}

/// Недорисованный контур, маска нулевой силы и маска по цвету без картинки ничего не меняют.
fn limits(mask: &Mask, place: &Place<'_>) -> bool {
    let closed = match &mask.shape {
        MaskShape::Color(_) => place.source.is_some(),
        MaskShape::Contour(points) => points.len() >= 3,
        MaskShape::Ellipse { .. }
        | MaskShape::Rectangle { .. }
        | MaskShape::Line
        | MaskShape::Object(_) => true,
    };
    closed && mask.opacity > 0.0
}

/// Складывает маски по порядку, каждую своим проходом.
fn draw(
    passes: &mut Passes,
    graph: &mut Graph,
    key: &Key,
    place: &Place<'_>,
    target: Image,
) -> Result<()> {
    // Первая маска складывается с пустотой, а режет целый кадр.
    let start = match key.masks.first().map(|mask| mask.operation) {
        Some(MaskOperation::Subtract | MaskOperation::Intersect) => 1.0,
        Some(MaskOperation::Add) | None => 0.0,
    };
    let mut previous = graph.canvas(Size::new(1, 1), MASK_FORMAT);
    graph.clear(previous, [start; 4]);
    for (index, mask) in key.masks.iter().enumerate() {
        let next = if index + 1 == key.masks.len() {
            target
        } else {
            graph.canvas(key.size.into(), MASK_FORMAT)
        };
        let parameters = parameters(mask, &key.space, key.size);
        let parameters = bytemuck::bytes_of(&parameters);
        let mut field = previous;
        if matches!(mask.shape, MaskShape::Contour(_)) {
            let size = Size::new(
                key.size.width.div_ceil(FIELD_STEP),
                key.size.height.div_ceil(FIELD_STEP),
            );
            field = graph.canvas(size, MASK_FORMAT);
            let request = MaskRequest {
                shader: Shader::ContourField,
                target: field,
                previous,
                field: previous,
                parameters,
            };
            passes.add_mask(graph, request)?;
        }
        if let (MaskShape::Color(range), Some(source)) = (&mask.shape, place.source) {
            let picked = color_mask::Picked {
                range,
                source,
                softness: mask.feather * place.pixels_per_unit,
            };
            field = color_mask::draw(passes, graph, &picked, key.size)?;
        }
        if let MaskShape::Object(object) = &mask.shape {
            let (space, size) = (&key.space, (key.size, place.pixels_per_unit));
            let drawn = place
                .objects
                .draw(passes, graph, (mask, object), space, size)?;
            // Список с предметом, который ещё не вырезан, сюда не попадает.
            field = drawn.unwrap_or(field);
        }
        let request = MaskRequest {
            shader: Shader::Mask,
            target: next,
            previous,
            field,
            parameters,
        };
        passes.add_mask(graph, request)?;
        previous = next;
    }
    Ok(())
}

fn parameters(mask: &Mask, space: &MaskSpace, size: PixelSize) -> Parameters {
    let anchored = match mask.anchor {
        MaskAnchor::Clip => space.clip,
        MaskAnchor::Frame => space.frame,
    };
    let to_shape = anchored.then(&geometry::into_shape(mask.center, mask.rotation_degrees));
    let mut segments = [[0.0; 4]; MAX_SEGMENTS];
    let mut count = 0;
    let half = |size: [f64; 2]| size.map(|side| (side / 2.0).max(0.01));
    // Половина ширины, половина высоты, радиус углов и вид фигуры — номер из `mask.wgsl`.
    let shape = match &mask.shape {
        MaskShape::Ellipse { size } => {
            let [x, y] = half(*size);
            [x, y, 0.0, 0.0]
        }
        MaskShape::Rectangle { size, roundness } => {
            let [x, y] = half(*size);
            [x, y, x.min(y) * roundness.clamp(0.0, 1.0), 1.0]
        }
        MaskShape::Line => [0.0, 0.0, 0.0, 2.0],
        MaskShape::Contour(points) => {
            for (place, segment) in segments.iter_mut().zip(flatten(points)) {
                *place = segment.map(|number| number as f32);
                count += 1;
            }
            [0.0, 0.0, 0.0, 3.0]
        }
        MaskShape::Color(_) | MaskShape::Object(_) => [0.0, 0.0, 0.0, 4.0],
    };
    let edge = [mask.feather.max(0.0), mask.expansion, mask.opacity, 0.0];
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    let operation = match mask.operation {
        MaskOperation::Add => 0.0,
        MaskOperation::Subtract => 1.0,
        MaskOperation::Intersect => 2.0,
    };
    Parameters {
        to_shape: geometry::shader_rows(&to_shape),
        shape: shape.map(|number| number as f32),
        edge: edge.map(|number| number as f32),
        mode: [
            flag(mask.inverted),
            operation,
            count as f32,
            FIELD_STEP as f32,
        ],
        presence: [
            mask.presence.clamp(0.0, 1.0) as f32,
            size.width as f32,
            size.height as f32,
            0.0,
        ],
        segments,
    }
}

/// Отрезки замкнутой кривой. Прямым сторонам хватает одного.
fn flatten(points: &[ContourPoint]) -> Vec<[f64; 4]> {
    // Модель не даёт поставить больше точек, чем отрезков; на изгибы делим остаток поровну.
    let steps = (MAX_SEGMENTS / points.len().max(1)).clamp(1, MAX_CURVE_STEPS);
    let mut segments = Vec::new();
    for (index, from) in points.iter().enumerate() {
        let to = &points[(index + 1) % points.len()];
        let straight = from.handle_out == [0.0; 2] && to.handle_in == [0.0; 2];
        let steps = if straight { 1 } else { steps };
        let mut last = from.position;
        for step in 1..=steps {
            let next = curve_point(from, to, step as f64 / steps as f64);
            segments.push([last[0], last[1], next[0], next[1]]);
            last = next;
        }
    }
    segments
}

/// Точка кубической кривой Безье между соседними точками контура.
fn curve_point(from: &ContourPoint, to: &ContourPoint, share: f64) -> [f64; 2] {
    let rest = 1.0 - share;
    let weights = [
        rest * rest * rest,
        3.0 * rest * rest * share,
        3.0 * rest * share * share,
        share * share * share,
    ];
    [0, 1].map(|axis| {
        let stops = [
            from.position[axis],
            from.position[axis] + from.handle_out[axis],
            to.position[axis] + to.handle_in[axis],
            to.position[axis],
        ];
        stops
            .iter()
            .zip(weights)
            .map(|(at, weight)| at * weight)
            .sum()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corner(x: f64, y: f64) -> ContourPoint {
        ContourPoint {
            position: [x, y],
            handle_in: [0.0; 2],
            handle_out: [0.0; 2],
        }
    }

    #[test]
    fn straight_sides_take_one_segment_and_the_contour_closes() {
        let triangle = [corner(0.0, 0.0), corner(10.0, 0.0), corner(0.0, 10.0)];
        let segments = flatten(&triangle);
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[2], [0.0, 10.0, 0.0, 0.0]);
    }

    #[test]
    fn the_longest_contour_fits_into_the_shader() {
        for count in [3, 10, 11, 64, 200, MAX_SEGMENTS] {
            let mut points = vec![corner(1.0, 2.0); count];
            for point in &mut points {
                point.handle_out = [5.0, 5.0];
            }
            let segments = flatten(&points);
            assert!((count..=MAX_SEGMENTS).contains(&segments.len()), "{count}");
        }
    }
}
