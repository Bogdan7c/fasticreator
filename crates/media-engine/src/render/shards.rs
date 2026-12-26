//! Разбитая картинка на холсте: сколько осколков и где они, знает только видеокарта.
use super::{
    FrameRenderer,
    copies::Finished,
    geometry::crop_window,
    passes::{ListRequest, Shader, TRANSPARENT, canvas},
    posture,
};
use crate::{
    error::Result,
    timeline::{PixelSize, Posture, VisualStyle},
};
use gpu::{Graph, Image, Load};

/// Поля те же, что у `Broken` в `shards.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    sides: [f32; 4],
    visible: [f32; 4],
    look: [f32; 4],
}

impl FrameRenderer {
    /// Пустой холст, на котором лежит одна эта картинка, целая или уже разбитая. Рисуют всегда всё: чего сейчас нет,
    /// видеокарта отбросит сама.
    pub(super) fn shattered(
        &mut self,
        graph: &mut Graph,
        finished: &Finished<'_>,
        style: &VisualStyle,
        (posture, edges): (&Posture, f32),
        (project, output): (PixelSize, PixelSize),
    ) -> Result<Image> {
        let target = canvas(graph, output);
        let skeleton = &posture.skeleton;
        if skeleton.cell_count == 0 {
            graph.clear(target, TRANSPARENT);
            return Ok(target);
        }
        let (width, height) = finished.extent.laid();
        let parameters = Parameters {
            sides: [
                width as f32,
                height as f32,
                project.width as f32,
                project.height as f32,
            ],
            visible: crop_window(style, finished.extent).map(|edge| edge as f32),
            look: [
                f32::from(finished.mask.is_some()),
                edges.max(0.0),
                posture.units.pixels,
                0.0,
            ],
        };
        let standing = posture::stand(&mut self.passes, graph, &[posture], [0.0; 2])?;
        let shards = posture.after.shards.as_ref().unwrap_or(&skeleton.bones);
        let request = ListRequest {
            label: "Shards",
            shader: Shader::Shards,
            target,
            load: Load::Clear(TRANSPARENT),
            // Своей маски может не быть: её место занимает картинка, а шейдер туда не смотрит.
            inputs: vec![finished.picture, finished.mask.unwrap_or(finished.picture)],
            parameters: bytemuck::bytes_of(&parameters).to_vec(),
            count: skeleton.cell_count,
            places: vec![standing.places, skeleton.cells.clone(), shards.clone()],
        };
        self.passes.add_list(graph, request)?;
        Ok(target)
    }
}
