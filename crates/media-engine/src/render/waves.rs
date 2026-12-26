//! Круги на воде поверх картинки клипа: лента расчёта становится полем высот, а оно сдвигает точки картинки.
use super::{
    colour::Picture,
    geometry::MaskSpace,
    passes::{Inputs, Passes, Shader, canvas},
};
use crate::{
    error::Result,
    timeline::{PixelSize, WaveFlow, WaveLook},
};
use gpu::{Draw, Graph};
use projection::Projection;

/// Поля те же, что у `WaveLook` в `wave_shared.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    to_frame: [[f32; 4]; 3],
    to_picture: [[f32; 4]; 3],
    pond: [f32; 4],
    grid: [u32; 4],
    sizes: [f32; 4],
}

/// Картинка `before` размера `size` сквозь рябь. Без изменений она остаётся, когда клип сложен в линию.
pub(super) fn rippled(
    (passes, graph): (&mut Passes, &mut Graph),
    (flow, look): (&WaveFlow, &WaveLook),
    (before, size): (Picture, PixelSize),
    space: &MaskSpace,
) -> Result<Picture> {
    let Some(parameters) = Parameters::of(flow, look, space) else {
        return Ok(before);
    };
    let parameters = bytemuck::bytes_of(&parameters);
    let [width, height] = flow.size;
    let field = canvas(graph, PixelSize { width, height });
    let target = canvas(graph, size);
    let steps = [
        (
            "Waves from the tape",
            Shader::WaveField,
            field,
            Vec::new(),
            vec![flow.before.0.buffer()?, flow.after.0.buffer()?],
        ),
        (
            "Ripples",
            Shader::WaveFace,
            target,
            vec![before.image, field],
            Vec::new(),
        ),
    ];
    for (label, shader, target, images, places) in steps {
        let inputs = Inputs {
            label,
            shader,
            target,
            images,
            parameters,
            places,
            bands: Draw::WHOLE,
        };
        passes.add_inputs(graph, inputs)?;
    }
    Ok(Picture {
        image: target,
        ..before
    })
}

impl Parameters {
    fn of(flow: &WaveFlow, look: &WaveLook, space: &MaskSpace) -> Option<Self> {
        let rows = |own: Projection| {
            own.rows()
                .map(|[x, y, whole]| [x as f32, y as f32, whole as f32, 0.0])
        };
        Some(Self {
            to_frame: rows(space.frame),
            to_picture: rows(space.frame.back()?),
            pond: [flow.corner[0], flow.corner[1], flow.sides[0], flow.sides[1]],
            grid: [
                flow.size[0],
                flow.size[1],
                flow.range(&flow.before).start as u32,
                flow.range(&flow.after).start as u32,
            ],
            sizes: [flow.part, flow.cell, look.bends, look.shine],
        })
    }
}

#[cfg(test)]
#[path = "waves_tests.rs"]
mod tests;
