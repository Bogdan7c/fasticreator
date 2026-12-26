//! Картинка, приколотая булавками, ложится на холст гибкой сеткой.
//!
//! Четыре шага. Сначала узнаём, где в картинке что-то есть. Потом — как далеко каждый узел сетки от
//! каждой булавки, если идти по непрозрачному: рука, висящая рядом с телом, от него далеко. По этим
//! расстояниям узел выбирает, за какими булавками ехать. Последний шаг рисует сетку. Первые два зависят
//! только от самой картинки, поэтому в смазе движения они общие на все его места.
use super::{
    FrameRenderer,
    geometry::{Extent, clip_rows, crop_window},
    passes::{Inputs, ListRequest, Shader, TRANSPARENT, canvas},
};
use crate::{
    error::Result,
    timeline::{MOST_PINS, Pinned, PixelSize, VisualStyle},
};
use gpu::{Draw, Format, Graph, Image, Load, Size};

/// Столько булавок помещается в одну точку карты расстояний.
const PINS_IN_A_TILE: usize = 4;
/// Сколько раз расстояния уточняются. Каждый раз путь может свернуть ещё один раз: у нарисованных
/// людей и букв поворотов меньше.
const TURNS: usize = 12;
/// Во сколько раз карта расстояний подробнее сетки: щель между рукой и телом у́же, чем шаг, с которым
/// картинку имеет смысл гнуть. Число то же, что `FINER` в `pins.wgsl`.
const FINER: u32 = 2;
/// Сколько раз расстояния сглаживаются: столько хватает, чтобы края не дрожали.
const EVENINGS: usize = 6;
/// Пределы сетки: реже — рука согнётся углом, чаще — разницы не видно, а работы больше.
const MESH: std::ops::RangeInclusive<u32> = 8..=256;

/// Поля те же, что у `Bend` в `pins.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    /// Узлов поперёк и вниз, число булавок, резкость влияния.
    grid: [f32; 4],
    /// Стороны картинки в пикселях проекта; есть ли своя маска.
    sides: [f32; 4],
    /// Видимая часть картинки в её uv.
    visible: [f32; 4],
    /// Точка клипа → холст, вместе с глубиной.
    onto: [[f32; 4]; 3],
    pins: [PinSlot; MOST_PINS],
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct PinSlot {
    /// Место на картинке и место на экране.
    places: [f32; 4],
    /// Поворот в радианах и логарифм размера: так размеры соседних булавок складываются поровну.
    turn_and_growth: [f32; 4],
}

/// Картинка, готовая гнуться: известно, что от чего далеко.
#[derive(Clone, Copy)]
pub(super) struct Rubber {
    picture: Image,
    /// Маска, которая гнётся вместе с картинкой.
    mask: Option<Image>,
    extent: Extent,
    grid: Size,
    ground: Image,
    reach: Image,
}

impl FrameRenderer {
    /// Готовит картинку. `style` нужен только обрезкой: место клипа здесь ещё не важно.
    pub(super) fn rubber(
        &mut self,
        graph: &mut Graph,
        (picture, mask): (Image, Option<Image>),
        extent: Extent,
        style: &VisualStyle,
        pinned: &Pinned,
    ) -> Result<Rubber> {
        let grid = nodes(extent, pinned.mesh);
        let parameters = Parameters::of(grid, extent, style, None, pinned, mask.is_some());
        let bytes = bytemuck::bytes_of(&parameters);
        let mut pass = |graph: &mut Graph, shader, target, images| {
            let request = Inputs {
                label: "Pins",
                shader,
                target,
                images,
                parameters: bytes,
                bands: Draw::WHOLE,
                places: Vec::new(),
            };
            self.passes.add_inputs(graph, request)
        };
        let finer = |nodes: u32| (nodes - 1) * FINER + 1;
        let spots = Size::new(finer(grid.width), finer(grid.height));
        let ground = graph.canvas(spots, Format::R16Float);
        // Своей маски может не быть: её место занимает картинка, а шейдер туда не смотрит.
        let own_mask = mask.unwrap_or(picture);
        pass(graph, Shader::PinsGround, ground, vec![picture, own_mask])?;
        let tiles = pinned.pins.len().min(MOST_PINS).div_ceil(PINS_IN_A_TILE);
        let map = Size::new(spots.width * tiles as u32, spots.height);
        let mut reach = graph.canvas(map, Format::Rgba16Float);
        pass(graph, Shader::PinsAhead, reach, vec![ground, ground])?;
        for _ in 0..TURNS {
            let next = graph.canvas(map, Format::Rgba16Float);
            pass(graph, Shader::PinsAround, next, vec![ground, reach])?;
            reach = next;
        }
        for _ in 0..EVENINGS {
            let next = graph.canvas(map, Format::Rgba16Float);
            pass(graph, Shader::PinsEvened, next, vec![ground, reach])?;
            reach = next;
        }
        let whole = graph.canvas(map, Format::Rgba16Float);
        pass(graph, Shader::PinsSpread, whole, vec![ground, reach])?;
        Ok(Rubber {
            picture,
            mask,
            extent,
            grid,
            ground,
            reach: whole,
        })
    }

    /// Пустой холст, на котором лежит одна эта картинка, согнутая как велят булавки.
    pub(super) fn bent(
        &mut self,
        graph: &mut Graph,
        rubber: &Rubber,
        style: &VisualStyle,
        pinned: &Pinned,
        (project, output): (PixelSize, PixelSize),
    ) -> Result<Image> {
        let Rubber {
            picture,
            mask,
            extent,
            grid,
            ground,
            reach,
        } = *rubber;
        let parameters = Parameters::of(grid, extent, style, Some(project), pinned, mask.is_some());
        let bytes = bytemuck::bytes_of(&parameters);
        let places = graph.canvas(grid, Format::Rgba32Float);
        let request = Inputs {
            label: "Pins",
            shader: Shader::PinsPlaces,
            target: places,
            images: vec![ground, reach],
            parameters: bytes,
            bands: Draw::WHOLE,
            places: Vec::new(),
        };
        self.passes.add_inputs(graph, request)?;
        let target = canvas(graph, output);
        let request = ListRequest {
            label: "Pins",
            shader: Shader::PinsMesh,
            target,
            load: Load::Clear(TRANSPARENT),
            inputs: vec![places, picture, mask.unwrap_or(picture)],
            parameters: bytes.to_vec(),
            count: ((grid.width - 1) * (grid.height - 1)) as usize,
            places: Vec::new(),
        };
        self.passes.add_list(graph, request)?;
        Ok(target)
    }
}

/// Узлы сетки: клетки выходят почти квадратными.
fn nodes(extent: Extent, mesh: u32) -> Size {
    let (width, height) = extent.laid();
    let mesh = f64::from(mesh.clamp(*MESH.start(), *MESH.end()));
    let cell = width.max(height) / mesh;
    let count = |side: f64| (side / cell).round().max(1.0) as u32 + 1;
    Size::new(count(width), count(height))
}

impl Parameters {
    fn of(
        grid: Size,
        extent: Extent,
        style: &VisualStyle,
        project: Option<PixelSize>,
        pinned: &Pinned,
        has_mask: bool,
    ) -> Self {
        let mut pins = [PinSlot::default(); MOST_PINS];
        for (slot, pin) in pins.iter_mut().zip(&pinned.pins) {
            let [x, y] = pin.rest;
            let [to_x, to_y] = pin.place;
            slot.places = [x, y, to_x, to_y].map(|number| number as f32);
            slot.turn_and_growth[0] = pin.turn_degrees.to_radians() as f32;
            slot.turn_and_growth[1] = pin.size.max(LEAST_SIZE).ln() as f32;
        }
        let (width, height) = extent.laid();
        Self {
            grid: [
                grid.width as f32,
                grid.height as f32,
                pinned.pins.len().min(MOST_PINS) as f32,
                pinned.falloff as f32,
            ],
            sides: [width as f32, height as f32, f32::from(has_mask), 0.0],
            visible: crop_window(style, extent).map(|edge| edge as f32),
            onto: project.map_or([[0.0; 4]; 3], |project| clip_rows(style, project)),
            pins,
        }
    }
}

/// Картинка размером в ноль свернулась бы в точку, а логарифма у нуля нет.
const LEAST_SIZE: f64 = 0.01;

#[cfg(test)]
#[path = "pins_tests.rs"]
mod tests;
