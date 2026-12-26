//! Гибкая картинка на холсте: сетка узелков, которую посчитала физика.
//!
//! Узелков немного, поэтому между ними шейдер ведёт гладкую поверхность, а складки освещает по её наклону. Клетки
//! рисуются от дальних к ближним: у ткани, которая легла сама на себя, видна верхняя.
use super::{
    FrameRenderer,
    copies::Finished,
    geometry::crop_window,
    passes::{ListRequest, Shader, TRANSPARENT, canvas},
};
use crate::{
    error::Result,
    timeline::{KnotMesh, LimpLook, PixelSize, VisualStyle},
};
use gpu::{Graph, Image, Load};

/// Четырёхугольников в стороне клетки картинки и в стороне буквы. Те же числа — `FINE` в шейдерах.
const FINE_CELL: u32 = 4;
const FINE_LETTER: u32 = 16;
pub(super) const QUADS_IN_A_CELL: u32 = FINE_CELL * FINE_CELL;
pub(super) const QUADS_IN_A_LETTER: u32 = FINE_LETTER * FINE_LETTER;

/// Поля те же, что у `Limp` в `limp_mesh.wgsl`, кроме списка клеток.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    sides: [f32; 4],
    visible: [f32; 4],
    look: [f32; 4],
}

/// Сетки в том виде, в каком их читает `limp_shared.wgsl`.
#[derive(Default)]
pub(super) struct Knots(pub(super) Vec<[f32; 4]>);

impl Knots {
    /// Добавляет сетку, сдвинув её на `shift`. Отдаёт, где она начинается; `None` — сетка испорчена.
    pub(super) fn add(&mut self, mesh: &KnotMesh, shift: [f32; 2]) -> Option<usize> {
        let rows = mesh.rows();
        if rows == 0 {
            return None;
        }
        let head = self.0.len();
        let [[left, top], [right, bottom]] = mesh.window;
        let [across, down] = shift;
        self.0.push([mesh.columns as f32, rows as f32, 0.0, 0.0]);
        self.0
            .push([left + across, top + down, right + across, bottom + down]);
        let places = mesh.places.iter();
        self.0
            .extend(places.map(|[x, y, near]| [x + across, y + down, *near, 0.0]));
        Some(head)
    }
}

/// Клетки всех сеток от дальних к ближним: начало сетки, столбец, ряд.
fn cells(pieces: &[KnotMesh], knots: &mut Knots) -> Vec<[f32; 4]> {
    let mut cells: Vec<(f32, [f32; 4])> = Vec::new();
    for mesh in pieces {
        let Some(head) = knots.add(mesh, [0.0; 2]) else {
            continue;
        };
        for row in 0..mesh.rows() - 1 {
            for column in 0..mesh.columns - 1 {
                let own = row * mesh.columns + column;
                if mesh.torn.contains(&own) {
                    continue;
                }
                let corners = [own, own + 1, own + mesh.columns, own + mesh.columns + 1];
                let near = corners.map(|knot| mesh.places[knot][2]).iter().sum();
                cells.push((near, [head as f32, column as f32, row as f32, 0.0]));
            }
        }
    }
    cells.sort_by(|(one, _), (other, _)| one.total_cmp(other));
    cells.into_iter().map(|(_, cell)| cell).collect()
}

impl FrameRenderer {
    /// Пустой холст, на котором лежит одна эта картинка. Места узелков — уже в кадре, поэтому от вида клипа здесь
    /// нужна только обрезка.
    pub(super) fn draped(
        &mut self,
        graph: &mut Graph,
        finished: &Finished<'_>,
        style: &VisualStyle,
        limp: &LimpLook,
        (project, output): (PixelSize, PixelSize),
    ) -> Result<Image> {
        let target = canvas(graph, output);
        let mut knots = Knots::default();
        let cells = cells(&limp.pieces, &mut knots);
        if cells.is_empty() {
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
                limp.shading.max(0.0),
                0.0,
                0.0,
            ],
        };
        let list = bytemuck::cast_slice(&cells);
        let request = ListRequest {
            label: "Limp",
            shader: Shader::LimpMesh,
            target,
            load: Load::Clear(TRANSPARENT),
            // Своей маски может не быть: её место занимает картинка, а шейдер туда не смотрит.
            inputs: vec![finished.picture, finished.mask.unwrap_or(finished.picture)],
            parameters: [bytemuck::bytes_of(&parameters), list].concat(),
            count: cells.len() * QUADS_IN_A_CELL as usize,
            knots: Some(knots),
        };
        self.passes.add_list(graph, request)?;
        Ok(target)
    }
}

#[cfg(test)]
#[path = "limp_tests.rs"]
mod tests;
