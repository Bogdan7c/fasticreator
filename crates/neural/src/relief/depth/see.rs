//! Увидеть кадр. С какого-то слоя плитки узнают друг о друге, далеко ли они, а общая метка становится меткой камеры.
//!
//! Сеть умеет смотреть на много кадров сразу: чётные слои видят один кадр, нечётные — все. У нас кадр один, поэтому
//! разница только в том, что в нечётных слоях у всех плиток место одинаковое.
use super::super::{
    eye::{block, cut},
    model::Tiles,
};
use crate::{
    attention::Turning,
    error::Result,
    kernel::Kernel,
    layers::{Activation, number},
    network::{Binding, Element, NetworkBuilder, TensorId},
    transformer::{EPSILON, HEAD},
    weights::Weights,
};

const BODY: &str = "model.backbone.pretrained";
const LENS: &str = "model.cam_dec";
/// Столько раз признаки берут по пути: после каждого из последних слоёв, что видят все кадры.
pub(super) const EXITS: usize = 4;
/// Самый медленный поворот отстаёт от самого быстрого во столько раз.
const SLOWEST: f32 = 100.0;

pub(super) struct Seen {
    /// Признаки плиток, от ранних к поздним.
    pub(super) exits: [TensorId; EXITS],
    /// Метка камеры после последнего слоя.
    pub(super) mark: TensorId,
}

pub(super) fn see<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    picture: TensorId,
    tiles: Tiles,
) -> Result<Seen> {
    let mut rows = cut(network, weights, BODY, picture, tiles)?;
    let name = |layer: usize| format!("{BODY}.blocks.{layer}");
    let layers = (0..)
        .take_while(|layer| weights.has(&format!("{}.norm1.weight", name(*layer))))
        .count();
    let turned = (0..layers)
        .find(|layer| weights.has(&format!("{}.attn.q_norm.weight", name(*layer))))
        .ok_or_else(|| network.error("ни один слой не знает о местах плиток"))?;
    if !layers.is_multiple_of(2) || layers < turned + 2 * EXITS - 1 {
        return Err(network.error(format!("слоёв {layers}, места знают с {turned}")));
    }
    let grid = tiles.grid();
    // Одно место внимания — одна голова одной плитки. Счёт мест с единицы: ноль у метки.
    let heads = network.shape(rows).channels / HEAD;
    let is_tile = format!("u32(place / {heads}u < {}u)", grid.places());
    let own = format!(
        "vec3u(place / {heads}u / {width}u + 1u, place / {heads}u % {width}u + 1u, {is_tile})",
        width = grid.width
    );
    let same = format!("vec3u(1u, 1u, {is_tile})");
    let side = grid.width.max(grid.height) + 1;

    let mut before = rows;
    let mut exits = Vec::with_capacity(EXITS);
    for layer in 0..layers {
        network.new_portion();
        let sees_all = layer >= turned && layer % 2 == 1;
        if layer == turned {
            rows = with_camera(network, weights, rows)?;
        }
        let turning = (layer >= turned).then_some(Turning {
            seat: if sees_all { &same } else { &own },
            slowest: SLOWEST,
            side,
        });
        if sees_all {
            before = rows;
        }
        rows = block(network, weights, &name(layer), rows, turning)?;
        if sees_all && layer + 2 * EXITS > layers {
            exits.push(exit(network, weights, [before, rows], tiles, exits.len())?);
        }
    }
    let last = grid.places();
    let mark = network.beside("relief.mark", before, rows)?;
    let mark = network.take("relief.mark.own", mark, last, 1)?;
    let exits = exits
        .try_into()
        .map_err(|exits: Vec<_>| network.error(format!("выходов {}", exits.len())))?;
    Ok(Seen { exits, mark })
}

/// Общая метка уступает место метке камеры.
fn with_camera<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    rows: TensorId,
) -> Result<TensorId> {
    let shape = network.shape(rows);
    let ([_, kinds, width], marks) = weights.floats::<3>(&format!("{BODY}.camera_token"))?;
    if width != shape.channels || kinds == 0 {
        return Err(network.error(format!("меток камеры {kinds} по {width} чисел")));
    }
    // Первая метка — у главного кадра, остальные — у добавочных, которых у нас не бывает.
    let own = network.table(&marks[..width as usize]);
    let output = network.tensor(shape);
    network.quads(
        "relief.camera",
        "select(source[source_start + index], own[index % LANES], index >= OTHERS)",
        vec![
            ("LANES", number(width / 4)),
            ("OTHERS", number((shape.places - 1) * width / 4)),
        ],
        vec![
            Binding::reads("source", Element::Float4, rows),
            Binding::constant("own", Element::Float4, own),
        ],
        output,
    );
    Ok(output)
}

/// Признаки плиток: каким их видел один кадр и какими — все вместе.
fn exit<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    [before, after]: [TensorId; 2],
    tiles: Tiles,
    number: usize,
) -> Result<TensorId> {
    let keep = Activation::Keep;
    let norm = format!("{BODY}.norm");
    let calm = network.layer_norm_with(weights, &norm, after, EPSILON, keep)?;
    let both = network.beside(&format!("relief.exit.{number}"), before, calm)?;
    // Метка камеры на картинке ничего не рисует.
    let own = format!("relief.exit.{number}.tiles");
    let both = network.take(&own, both, 0, tiles.grid().places())?;
    network.layer_norm_with(weights, "model.head.norm", both, EPSILON, keep)
}

/// Углы, которые объектив видит по высоте и по ширине.
pub(super) fn lens<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    mark: TensorId,
) -> Result<TensorId> {
    network.new_portion();
    let mut rows = mark;
    for layer in ["backbone.0", "backbone.2", "fc_fov.0"] {
        let name = format!("{LENS}.{layer}");
        let kernel = Kernel::dense(weights, &name)?.in_quads();
        rows = network.dense_kernel(&name, &kernel, rows, Activation::Relu)?;
    }
    Ok(rows)
}
