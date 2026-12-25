//! Проход, который складывает слой со всех мест, где он побывал за выдержку.
use super::super::{
    Backdrop,
    geometry::Stand,
    layers::Blending,
    passes::{self, Inputs, Passes, Shader},
};
use crate::{
    error::Result,
    timeline::{MOST_SAMPLES, PixelSize},
};
use gpu::{Format, Graph, Image, Size};
use std::num::NonZeroU32;

/// Поля те же, что у `Stand` в `sweep.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Place {
    /// Строки перевода точки холста в uv картинки.
    to_picture: [[f32; 4]; 3],
    visible: [f32; 4],
}

/// Поля те же, что у `Sweep` в `sweep.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    bounds: [f32; 4],
    counts: [f32; 4],
    modes: [f32; 4],
    layer: [f32; 4],
    places: [Place; MOST_SAMPLES as usize],
}

/// Насколько виден смазанный слой. Всё это берётся на момент кадра.
#[derive(Clone, Copy)]
pub(in crate::render) struct SweptLook {
    pub(in crate::render) opacity: f64,
    pub(in crate::render) backdrop: Backdrop,
    /// Маска на самой картинке: едет вместе с ней.
    pub(in crate::render) on_picture: Option<Image>,
    /// Маска во весь холст: стоит на месте.
    pub(in crate::render) on_canvas: Option<Image>,
}

/// Где копится смаз из многих проходов.
const SUM_FORMAT: Format = Format::Rgba32Float;

/// Больше столько чтений картинки за один заход не делаем: видеокарта рисует ещё и интерфейс.
const READS_IN_A_BAND: f64 = 60_000_000.0;

/// Кладёт слой на холст так, как его увидела бы камера: среднее всех его мест в свете. Каждое место
/// ложится на то, что под слоем, как обычный слой, поэтому стоящий и едущий слой одинаково ярки, а
/// режимы наложения работают как всегда.
///
/// Картинки приходят по одной: у титра с летящими буквами их десятки, и видеопамяти под все сразу
/// ушло бы больше, чем под весь остальной кадр.
pub(in crate::render) struct Sweeping {
    ground: Image,
    output: PixelSize,
    look: SweptLook,
    blending: Blending,
    /// Где слой успел побывать.
    bounds: [f64; 4],
    /// Сколько мест всего и сколько уже сложено.
    total: usize,
    done: usize,
    sum: Option<Image>,
}

impl Sweeping {
    /// `stands` — все места слоя, сколько бы картинок на них ни пришлось.
    pub(in crate::render) fn new(
        (ground, output): (Image, PixelSize),
        stands: &[Stand],
        look: SweptLook,
        blending: Blending,
    ) -> Self {
        Self {
            ground,
            output,
            look,
            blending,
            bounds: bounds(stands, output),
            total: stands.len(),
            done: 0,
            sum: None,
        }
    }

    /// Складывает картинку со следующих её мест.
    pub(in crate::render) fn add(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        picture: Image,
        stands: &[Stand],
    ) -> Result<()> {
        for part in stands.chunks(MOST_SAMPLES as usize) {
            self.add_part(passes, graph, picture, part)?;
        }
        Ok(())
    }

    /// Холст вместе со слоем.
    pub(in crate::render) fn finish(self) -> Image {
        debug_assert_eq!(self.done, self.total, "сложены не все места");
        self.sum.unwrap_or(self.ground)
    }

    fn add_part(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        picture: Image,
        stands: &[Stand],
    ) -> Result<()> {
        self.done += stands.len();
        let is_last = self.done == self.total;
        let target = if is_last {
            passes::canvas(graph, self.output)
        } else {
            graph.canvas(self.output.into(), SUM_FORMAT)
        };
        let nothing = graph.canvas(Size::new(1, 1), passes::WORKING_FORMAT);
        graph.clear(nothing, passes::TRANSPARENT);
        let parameters = self.parameters(stands, is_last);
        let request = Inputs {
            label: "Motion blur",
            shader: Shader::Sweep,
            target,
            images: vec![
                self.ground,
                self.sum.unwrap_or(nothing),
                picture,
                self.look.on_picture.unwrap_or(nothing),
                self.look.on_canvas.unwrap_or(nothing),
            ],
            parameters: bytemuck::bytes_of(&parameters),
            bands: bands(&self.bounds, self.output, stands.len()),
        };
        passes.add_inputs(graph, request)?;
        self.sum = Some(target);
        Ok(())
    }

    fn parameters(&self, stands: &[Stand], is_last: bool) -> Parameters {
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        let look = &self.look;
        let masks = flag(look.on_picture.is_some()) + 2.0 * flag(look.on_canvas.is_some());
        let [outgoing, incoming, progress] = self.blending.numbers();
        Parameters {
            bounds: self.bounds.map(|side| side as f32),
            counts: [
                stands.len() as f32,
                1.0 / self.total as f32,
                flag(self.sum.is_none()),
                flag(is_last),
            ],
            modes: [outgoing, incoming, progress, masks],
            layer: [
                look.opacity.clamp(0.0, 1.0) as f32,
                flag(look.backdrop == Backdrop::Black),
                0.0,
                0.0,
            ],
            places: std::array::from_fn(|index| {
                let place = stands.get(index).and_then(place);
                place.unwrap_or(bytemuck::Zeroable::zeroed())
            }),
        }
    }
}

/// `None` — слой в этот миг сложен в линию: места он не занимает, но время идёт.
fn place(stand: &Stand) -> Option<Place> {
    Some(Place {
        to_picture: stand.to_picture()?,
        visible: stand.visible.map(|side| side as f32),
    })
}

/// Прямоугольник холста, в котором слой успел побывать.
fn bounds(stands: &[Stand], output: PixelSize) -> [f64; 4] {
    let whole = [0.0, 0.0, f64::from(output.width), f64::from(output.height)];
    let mut found = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for stand in stands {
        // Наклонённый слой уходит за горизонт: где он кончается, не сказать.
        let Some(corners) = stand.corners() else {
            return whole;
        };
        for [x, y] in corners {
            found = [
                found[0].min(x),
                found[1].min(y),
                found[2].max(x),
                found[3].max(y),
            ];
        }
    }
    // Край сглажен в пределах пикселя.
    [
        (found[0] - 1.0).max(0.0),
        (found[1] - 1.0).max(0.0),
        (found[2] + 1.0).min(whole[2]),
        (found[3] + 1.0).min(whole[3]),
    ]
}

/// Полосы режут весь холст поровну, поэтому самая тяжёлая проходит слой во всю его ширину.
fn bands(bounds: &[f64; 4], output: PixelSize, places: usize) -> NonZeroU32 {
    let area = (bounds[2] - bounds[0]).max(0.0) * f64::from(output.height);
    let bands = (area * places as f64 / READS_IN_A_BAND).ceil();
    NonZeroU32::new(bands as u32).unwrap_or(NonZeroU32::MIN)
}
