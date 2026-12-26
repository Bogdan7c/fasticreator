//! Гибкая картинка на холсте: сетка узелков, которую посчитала физика. Сами узелки процессор не видит.
//!
//! Узелков немного, поэтому между ними шейдер ведёт гладкую поверхность, а складки освещает по её наклону. Клетки
//! рисуются от дальних к ближним: у ткани, которая легла сама на себя, видна верхняя.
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

/// Четырёхугольников в стороне клетки картинки и в стороне буквы. Те же числа — `FINE` в шейдерах.
const FINE_CELL: u32 = 4;
const FINE_LETTER: u32 = 16;
pub(super) const QUADS_IN_A_CELL: u32 = FINE_CELL * FINE_CELL;
pub(super) const QUADS_IN_A_LETTER: u32 = FINE_LETTER * FINE_LETTER;

/// Поля те же, что у `Limp` в `limp_mesh.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    sides: [f32; 4],
    visible: [f32; 4],
    look: [f32; 4],
}

impl FrameRenderer {
    /// Пустой холст, на котором лежит одна эта картинка. Места узелков — уже в кадре, поэтому от вида клипа здесь
    /// нужна только обрезка.
    pub(super) fn draped(
        &mut self,
        graph: &mut Graph,
        finished: &Finished<'_>,
        style: &VisualStyle,
        (posture, shading): (&Posture, f32),
        (project, output): (PixelSize, PixelSize),
    ) -> Result<Image> {
        let target = canvas(graph, output);
        let cells = posture.skeleton.cell_count;
        if cells == 0 {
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
                shading.max(0.0),
                0.0,
                0.0,
            ],
        };
        let standing = posture::stand(&mut self.passes, graph, &[posture], [0.0; 2])?;
        let ordered = posture::drape_order(&mut self.passes, graph, posture, &standing)?;
        let request = ListRequest {
            label: "Limp",
            shader: Shader::LimpMesh,
            target,
            load: Load::Clear(TRANSPARENT),
            // Своей маски может не быть: её место занимает картинка, а шейдер туда не смотрит.
            inputs: vec![finished.picture, finished.mask.unwrap_or(finished.picture)],
            parameters: bytemuck::bytes_of(&parameters).to_vec(),
            count: cells * QUADS_IN_A_CELL as usize,
            places: vec![standing.places, ordered],
        };
        self.passes.add_list(graph, request)?;
        Ok(target)
    }
}
