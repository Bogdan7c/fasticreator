//! Маска по цвету: точки картинки, которые попадают в диапазон, и мягкий край вокруг них.
use super::{
    colour::{Picture, Space},
    mask::MASK_FORMAT,
    passes::{MaskRequest, Passes, Shader},
};
use crate::{color_range::ColorRange, error::Result, timeline::PixelSize};
use gpu::{Graph, Image, Size};

/// Размытие берёт столько отсчётов в каждую сторону; то же число стоит в `color_mask.wgsl`.
const STEPS: f64 = 12.0;
/// Во сколько раз самое большее уменьшается размытая маска: мелочей на ней уже нет.
const MOST_SHRUNK: f64 = 8.0;

/// Что выбрать и у какой картинки.
pub(super) struct Picked<'a> {
    pub(super) range: &'a ColorRange,
    pub(super) source: Picture,
    /// Радиус мягкого края в точках маски.
    pub(super) softness: f64,
}

/// Параметры `color_mask.wgsl`; порядок полей тот же.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    range: [[f32; 4]; 2],
    tone: [f32; 4],
    reach: [f32; 4],
}

/// Рисует маску размера `size`. Мягкая может оказаться меньше: её растянет тот, кто читает.
pub(super) fn draw(
    passes: &mut Passes,
    graph: &mut Graph,
    picked: &Picked<'_>,
    size: PixelSize,
) -> Result<Image> {
    let tone = picked.source.tone;
    let space = match picked.source.space {
        Space::Light => 0.0,
        Space::Grade => 1.0,
        Space::Screen => 2.0,
    };
    let film = f32::from(u8::from(tone.is_film()));
    let parameters = Parameters {
        range: picked.range.numbers(),
        tone: [
            tone.peak() as f32,
            tone.luminance_share() as f32,
            film,
            space,
        ],
        reach: [0.0; 4],
    };
    let sharp = graph.canvas(size.into(), MASK_FORMAT);
    let request = MaskRequest {
        shader: Shader::ColorRange,
        target: sharp,
        previous: picked.source.image,
        field: picked.source.image,
        parameters: bytemuck::bytes_of(&parameters),
    };
    passes.add_mask(graph, request)?;
    soften(passes, graph, sharp, picked.softness, size)
}

/// Размывает край маски размера `size`. `softness` — радиус в её точках. Мягкая может оказаться меньше: её
/// растянет тот, кто читает.
pub(super) fn soften(
    passes: &mut Passes,
    graph: &mut Graph,
    sharp: Image,
    softness: f64,
    size: PixelSize,
) -> Result<Image> {
    if softness < 0.5 {
        return Ok(sharp);
    }
    let shrink = (softness / STEPS).floor().clamp(1.0, MOST_SHRUNK) as u32;
    let small = Size::new(size.width.div_ceil(shrink), size.height.div_ceil(shrink));
    let reach = |side: u32| (softness / f64::from(side.max(1))) as f32;
    let mut picture = sharp;
    for [x, y] in [[reach(size.width), 0.0], [0.0, reach(size.height)]] {
        // Диапазон цвета размытию не нужен, но место в параметрах у них общее.
        let parameters = Parameters {
            range: [[0.0; 4]; 2],
            tone: [0.0; 4],
            reach: [x, y, 0.0, 0.0],
        };
        let target = graph.canvas(small, MASK_FORMAT);
        let request = MaskRequest {
            shader: Shader::Soften,
            target,
            previous: picture,
            field: picture,
            parameters: bytemuck::bytes_of(&parameters),
        };
        passes.add_mask(graph, request)?;
        picture = target;
    }
    Ok(picture)
}
