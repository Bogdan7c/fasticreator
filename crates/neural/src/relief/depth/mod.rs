//! Depth Anything 3 (ByteDance, Apache-2.0): насколько далеко каждая точка кадра и какой у камеры объектив.
//!
//! Наклон поверхностей сеть не называет, но он следует из глубины соседних точек. Вторая голова исходной программы
//! рисует лучи камеры; нам хватает объектива, поэтому её весов мы не читаем.
mod head;
mod see;

use super::{model::Tiles, mould::ANSWER};
use crate::{
    error::Result,
    layers::number,
    network::{Binding, Element, NetworkBuilder, Operation, Shape, TensorId},
    picture::Grid,
    weights::Weights,
};

/// По стольким точкам в каждую сторону проводится плоскость, чей наклон достаётся точке. На снимках с лазерным
/// замером окна от 5 до 11 точек дают одно и то же: 7 — середина.
const REACH: u32 = 3;
/// Менее уверенных точек сеть не видит: обычно это небо. На тех же снимках порог сохраняет 97 % настоящих
/// плоскостей. Жёстче — теряются дальние стены, а прямоугольник, найденный в небе, никому не мешает.
const SURE: &str = "1e-4";

/// Ответ о каждой точке и сколько точек по сторонам.
pub(super) fn survey<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    picture: TensorId,
    tiles: Tiles,
) -> Result<(TensorId, Grid)> {
    let seen = see::see(network, weights, picture, tiles)?;
    let lens = see::lens(network, weights, seen.mark)?;
    let depth = head::draw(network, weights, seen.exits, tiles)?;
    network.new_portion();
    let grid = tiles.picture();
    Ok((answer(network, depth, lens, grid), grid))
}

/// Из глубины и объектива — место точки и наклон поверхности вокруг неё.
fn answer(
    network: &mut NetworkBuilder<'_>,
    depth: TensorId,
    lens: TensorId,
    grid: Grid,
) -> TensorId {
    let output = network.tensor(Shape {
        places: grid.places(),
        channels: ANSWER,
    });
    network.operation(Operation {
        label: "relief.depth.answer".into(),
        body: include_str!("../shaders/depth_answer.wgsl"),
        constants: vec![
            ("WIDTH", number(grid.width)),
            ("HEIGHT", number(grid.height)),
            ("REACH", format!("{REACH}")),
            ("SURE", SURE.into()),
            ("COUNT", number(grid.places())),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("depth", Element::Float4, depth),
            Binding::reads("lens", Element::Float4, lens),
            Binding::writes("result", output),
        ],
        groups: grid.places().div_ceil(64),
    });
    output
}

#[cfg(test)]
mod tests;
