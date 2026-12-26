//! Вода, песок и снег на холсте. Места крупинок лежат в видеопамяти, и рисование берёт их прямо оттуда.
use super::{
    FrameRenderer,
    geometry::Room,
    passes::{Inputs, ListRequest, Shader, TRANSPARENT, canvas},
};
use crate::{
    error::Result,
    timeline::{Matter, MatterFlow, MatterLook, MatterTexture, PixelSize},
};
use gpu::{Draw, Graph, Image, Load};

/// Поля те же, что у `Look` в `matter_shared.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    canvas: [f32; 4],
    basin: [f32; 4],
    grains: [u32; 4],
    sizes: [f32; 4],
    color: [f32; 4],
    light: [f32; 4],
}

/// Радиус пятна в клетках: меньше — край рябит от крупинок, больше — тонкие струи пропадают.
const SPOT: f64 = 1.25;
/// Точек поля в клетке: край потом сглаживают, и подробнее не нужно.
const FIELD_POINTS: f64 = 5.0;
/// Между крупинками в покое — полклетки.
const APART: f64 = 0.5;

/// Крупинки и как они выглядят.
struct Heap<'a> {
    flow: &'a MatterFlow,
    look: &'a MatterLook,
}

impl FrameRenderer {
    /// Холст с веществом. `None` вместо него — показывать нечего.
    pub(super) fn matter_picture(
        &mut self,
        graph: &mut Graph,
        matter: Option<&Matter>,
        room: &Room,
    ) -> Result<Image> {
        let target = canvas(graph, room.size);
        let grains = match matter {
            Some(Matter::Gas { flow, look }) => {
                self.gas_picture(graph, (flow, look), room, target)?;
                return Ok(target);
            }
            Some(Matter::Grains { flow, look }) if flow.grains > 0 => Heap { flow, look },
            _ => {
                graph.clear(target, TRANSPARENT);
                return Ok(target);
            }
        };
        let matter = &grains;
        let whole = Parameters::of(matter, room, room.pixels_per_unit);
        self.surface(graph, matter, room, &whole, target)?;
        if let MatterTexture::Grainy { .. } = matter.look.texture {
            let request = Self::list("Matter grains", Shader::MatterGrit, matter, &whole, target)?;
            self.passes.add_list(
                graph,
                ListRequest {
                    load: Load::Keep,
                    ..request
                },
            )?;
        }
        Ok(target)
    }

    /// Сплошная поверхность: у зёрен она подложка, чтобы сквозь кучу ничего не просвечивало.
    fn surface(
        &mut self,
        graph: &mut Graph,
        matter: &Heap<'_>,
        room: &Room,
        whole: &Parameters,
        target: Image,
    ) -> Result<()> {
        let points = (FIELD_POINTS / f64::from(matter.flow.cell)).min(room.pixels_per_unit);
        let (width, height) = room.extent.laid();
        let side = |length: f64| (length * points).ceil().max(1.0) as u32;
        let size = PixelSize {
            width: side(width),
            height: side(height),
        };
        let heap = canvas(graph, size);
        let parameters = Parameters::of(matter, room, points);
        let request = Self::list(
            "Matter field",
            Shader::MatterHeap,
            matter,
            &parameters,
            heap,
        )?;
        self.passes.add_list(graph, request)?;
        let mut smoothed = heap;
        for along in [0.0, 1.0] {
            let mut way = parameters;
            way.canvas[3] = along;
            let next = canvas(graph, size);
            self.passes.add_inputs(
                graph,
                Inputs {
                    label: "Matter field without ripples",
                    shader: Shader::MatterSmooth,
                    target: next,
                    images: vec![smoothed],
                    parameters: bytemuck::bytes_of(&way),
                    places: Vec::new(),
                    bands: Draw::WHOLE,
                },
            )?;
            smoothed = next;
        }
        self.passes.add_inputs(
            graph,
            Inputs {
                label: "Matter surface",
                shader: Shader::MatterFace,
                target,
                images: vec![heap, smoothed],
                parameters: bytemuck::bytes_of(whole),
                places: Vec::new(),
                bands: Draw::WHOLE,
            },
        )
    }

    fn list(
        label: &'static str,
        shader: Shader,
        matter: &Heap<'_>,
        parameters: &Parameters,
        target: Image,
    ) -> Result<ListRequest<'static>> {
        let flow = matter.flow;
        Ok(ListRequest {
            label,
            shader,
            target,
            load: Load::Clear(TRANSPARENT),
            inputs: Vec::new(),
            parameters: bytemuck::bytes_of(parameters).to_vec(),
            count: flow.grains,
            places: vec![flow.before.0.buffer()?, flow.after.0.buffer()?],
        })
    }
}

impl Parameters {
    /// `points` — сколько точек холста в точке проекта.
    fn of(matter: &Heap<'_>, room: &Room, points: f64) -> Self {
        let Heap { flow, look } = matter;
        let (width, height) = room.extent.laid();
        let cell = f64::from(flow.cell);
        let (is_grainy, foam, size, mottled) = match look.texture {
            MatterTexture::Smooth { foam } => (0, foam, 0.0, 0.0),
            MatterTexture::Grainy { size, mottled } => (1, 0.0, size, mottled),
        };
        Self {
            canvas: [width / 2.0, height / 2.0, points, 0.0].map(|side| side as f32),
            basin: [flow.corner[0], flow.corner[1], flow.sides[0], flow.sides[1]],
            grains: [
                flow.range(&flow.before).start as u32,
                flow.range(&flow.after).start as u32,
                flow.grains as u32,
                is_grainy,
            ],
            sizes: [
                flow.part,
                (SPOT * cell) as f32,
                (APART * cell) as f32 * 0.62 * size,
                flow.apart,
            ],
            color: look.color,
            light: [look.shine, foam, mottled, flow.cell],
        }
    }
}

#[cfg(test)]
#[path = "matter_tests.rs"]
mod tests;
