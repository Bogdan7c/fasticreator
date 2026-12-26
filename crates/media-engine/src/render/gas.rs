//! Дым и огонь на холсте: лента расчёта становится картинкой, на неё ложатся свет и тень, и она растягивается на кадр.
use super::{
    FrameRenderer,
    geometry::Room,
    passes::{Inputs, Shader, canvas},
};
use crate::{
    error::Result,
    timeline::{GasFlow, GasLook, PixelSize},
};
use gpu::{Draw, Graph, Image};

/// Поля те же, что у `GasLook` в `gas_shared.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    canvas: [f32; 4],
    air: [f32; 4],
    grid: [u32; 4],
    sizes: [f32; 4],
    smoke: [f32; 4],
    flame: [f32; 4],
}

/// Густота, при которой обычный дым почти непрозрачен.
const VEILS: f32 = 2.6;

impl FrameRenderer {
    pub(super) fn gas_picture(
        &mut self,
        graph: &mut Graph,
        (flow, look): (&GasFlow, &GasLook),
        room: &Room,
        target: Image,
    ) -> Result<()> {
        let parameters = Parameters::of(flow, look, room);
        let parameters = bytemuck::bytes_of(&parameters);
        let [width, height] = flow.size;
        let size = PixelSize { width, height };
        let (field, lighted) = (canvas(graph, size), canvas(graph, size));
        let steps = [
            (
                "Gas from the tape",
                Shader::GasField,
                field,
                Vec::new(),
                vec![flow.before.0.buffer()?, flow.after.0.buffer()?],
            ),
            (
                "Light in the gas",
                Shader::GasLight,
                lighted,
                vec![field],
                Vec::new(),
            ),
            ("Gas", Shader::GasFace, target, vec![lighted], Vec::new()),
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
            self.passes.add_inputs(graph, inputs)?;
        }
        Ok(())
    }
}

impl Parameters {
    fn of(flow: &GasFlow, look: &GasLook, room: &Room) -> Self {
        let (width, height) = room.extent.laid();
        let half = [width / 2.0, height / 2.0, room.pixels_per_unit, 0.0];
        Self {
            canvas: half.map(|side| side as f32),
            air: [flow.corner[0], flow.corner[1], flow.sides[0], flow.sides[1]],
            grid: [
                flow.size[0],
                flow.size[1],
                flow.range(&flow.before).start as u32,
                flow.range(&flow.after).start as u32,
            ],
            sizes: [
                flow.part,
                f32::from(u8::from(flow.burns)),
                look.thickness * VEILS,
                look.shading,
            ],
            smoke: look.smoke,
            flame: look.flame,
        }
    }
}

#[cfg(test)]
#[path = "gas_tests.rs"]
mod tests;
