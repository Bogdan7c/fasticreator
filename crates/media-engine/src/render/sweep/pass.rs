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
use gpu::{Buffer, Format, Graph, Image, Size};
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
    ride: [f32; 4],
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

/// Позы тела, с которым слой едет: по одной на каждое место подряд.
#[derive(Clone)]
pub(in crate::render) struct SweptRide {
    pub(in crate::render) places: Buffer,
    /// Мест в одной позе и какое из них — тело клипа.
    pub(in crate::render) length: usize,
    pub(in crate::render) head: usize,
    /// Пикселей холста в пикселе проекта.
    pub(in crate::render) pixels_per_unit: f64,
    /// Отпустили ли тело к каждому из мест: до этого его ведёт анимация.
    pub(in crate::render) is_carried: Vec<bool>,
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
    ride: Option<SweptRide>,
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
            ride: None,
        }
    }

    /// Слой едет вместе с телом: где он побывал, найдёт сама видеокарта.
    pub(in crate::render) fn carried_by(mut self, ride: SweptRide) -> Self {
        let PixelSize { width, height } = self.output;
        self.bounds = [0.0, 0.0, f64::from(width), f64::from(height)];
        self.ride = Some(ride);
        self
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
        let first = self.done;
        self.done += stands.len();
        let is_last = self.done == self.total;
        let target = if is_last {
            passes::canvas(graph, self.output)
        } else {
            graph.canvas(self.output.into(), SUM_FORMAT)
        };
        let nothing = graph.canvas(Size::new(1, 1), passes::WORKING_FORMAT);
        graph.clear(nothing, passes::TRANSPARENT);
        let parameters = self.parameters(stands, first, is_last);
        let places = match &self.ride {
            Some(ride) => ride.places.clone(),
            // Вход шейдера обязан быть занят, даже когда слой никто не везёт.
            None => passes.gpu().create_geometry(&[&[0_u8; 32]])?,
        };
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
            places: vec![places],
        };
        passes.add_inputs(graph, request)?;
        self.sum = Some(target);
        Ok(())
    }

    fn parameters(&self, stands: &[Stand], first: usize, is_last: bool) -> Parameters {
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
                self.ride.as_ref().map_or(0.0, |ride| ride.length as f32),
                self.ride
                    .as_ref()
                    .map_or(0.0, |ride| ride.pixels_per_unit as f32),
            ],
            ride: [
                self.ride.as_ref().map_or(0.0, |ride| ride.head as f32),
                first as f32,
                0.0,
                0.0,
            ],
            places: std::array::from_fn(|index| {
                let place = stands.get(index).and_then(place);
                let mut place: Place = place.unwrap_or(bytemuck::Zeroable::zeroed());
                let ride = self.ride.as_ref();
                let is_carried = ride.and_then(|ride| ride.is_carried.get(first + index));
                place.to_picture[0][3] = flag(is_carried == Some(&true));
                place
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
