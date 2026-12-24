//! Понять, что на куске: ViTDet. Плитки смотрят друг на друга окошками, а каждый третий слой — на весь
//! кусок сразу, и после него соседние плитки ещё раз сверяются свёрткой.
use super::model::TILE;
use crate::{
    area::Area,
    error::Result,
    kernel::Kernel,
    layers::Activation,
    network::{NetworkBuilder, TensorId},
    picture::{Grid, Pace},
    stretch::stretched,
    transformer::{Attention, HEAD, PICTURE_EPSILON},
    weights::Weights,
};

const BODY: &str = "backbone.embeddings";
const LAYERS: &str = "backbone.encoder.layer";

/// Сколько мест по стороне окна у слоя: на каждое расстояние у него свой ряд чисел.
fn window(weights: &Weights<'_>, layer: usize) -> Result<u32> {
    let ([distances, _], _) =
        weights.floats::<2>(&format!("{LAYERS}.{layer}.attention.rel_pos_h"))?;
    Ok(distances.div_ceil(2))
}

fn layers(weights: &Weights<'_>) -> usize {
    let is_known = |layer: &usize| weights.has(&format!("{LAYERS}.{layer}.norm1.weight"));
    (0..).take_while(is_known).count()
}

/// Сколько плиток по стороне куска: столько же мест у слоёв, которые смотрят на весь кусок.
pub(super) fn tiles(network: &NetworkBuilder<'_>, weights: &Weights<'_>) -> Result<u32> {
    let sides = (0..layers(weights)).map(|layer| window(weights, layer));
    let widest = sides.collect::<Result<Vec<_>>>()?.into_iter().max();
    widest.ok_or_else(|| network.error("нет ни одного слоя"))
}

pub(super) fn see<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    picture: TensorId,
    tiles: u32,
) -> Result<TensorId> {
    let grid = Grid::square(tiles);
    let mut rows = cut(network, weights, picture, grid)?;
    for layer in 0..layers(weights) {
        network.new_portion();
        rows = block(network, weights, layer, rows, grid)?;
    }
    Ok(rows)
}

/// Режет кусок на плитки и прибавляет каждой её место.
fn cut<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    picture: TensorId,
    grid: Grid,
) -> Result<TensorId> {
    let name = format!("{BODY}.projection");
    let kernel = Kernel::window(weights, &name)?;
    if kernel.side != TILE {
        return Err(network.error(format!("плитка {}, а не {TILE}", kernel.side)));
    }
    let points = Grid::square(grid.width * TILE);
    let cut = network.picture_conv(
        &name,
        &kernel,
        (picture, points),
        Pace::Tile,
        Activation::Keep,
    )?;
    let ([_, places, width], known) =
        weights.floats::<3>(&format!("{BODY}.position_embeddings"))?;
    // Первое место таблицы принадлежало общей метке, у этой сети её нет.
    let side = places.saturating_sub(1).isqrt();
    if width != kernel.outputs || side == 0 || side * side + 1 != places {
        return Err(network.error(format!("мест {places} по {width} чисел")));
    }
    let table = stretched(&known[width as usize..], side, width, grid, 0.0);
    network.add_table("matte.places", cut, &table)
}

fn block<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    layer: usize,
    rows: TensorId,
    grid: Grid,
) -> Result<TensorId> {
    let name = format!("{LAYERS}.{layer}");
    let keep = Activation::Keep;
    let calm = |network: &mut NetworkBuilder<'w>, part: &str, rows, after| {
        let part = format!("{name}.{part}");
        network.layer_norm_with(weights, &part, rows, PICTURE_EPSILON, after)
    };
    let near = calm(network, "norm1", rows, keep)?;
    let asked = Kernel::dense(weights, &format!("{name}.attention.qkv"))?;
    let width = asked.inputs;
    let mut part = |label: &str, number: u32| -> Result<TensorId> {
        let own = asked.part(number * width..(number + 1) * width)?;
        network.dense_kernel(&format!("{name}.{label}"), &own, near, keep)
    };
    let parts = Attention {
        queries: part("queries", 0)?,
        keys: part("keys", 1)?,
        values: part("values", 2)?,
    };
    let distances = |axis: &str| -> Result<Vec<f32>> {
        let name = format!("{name}.attention.rel_pos_{axis}");
        let ([_, head], known) = weights.floats::<2>(&name)?;
        if head == HEAD {
            Ok(known)
        } else {
            Err(network.error(format!("{name}: в голове {head} чисел")))
        }
    };
    let area = Area {
        grid: grid.width,
        side: window(weights, layer)?,
        below: distances("h")?,
        aside: distances("w")?,
        // Пустое место — нули, и от слоя остаётся один его сдвиг.
        empty: asked.bias[width as usize..].to_vec(),
    };
    let answer = network.attend_area(&format!("{name}.attend"), parts, &area)?;
    let mixed = network.dense(weights, &format!("{name}.attention.proj"), answer, keep)?;
    let rows = network.add(&format!("{name}.join"), rows, mixed)?;

    let near = calm(network, "norm2", rows, keep)?;
    let wide = network.dense(weights, &format!("{name}.mlp.fc1"), near, Activation::Gelu)?;
    let narrow = network.dense(weights, &format!("{name}.mlp.fc2"), wide, keep)?;
    let rows = network.add(&format!("{name}.end"), rows, narrow)?;
    if !weights.has(&format!("{name}.residual.conv1.weight")) {
        return Ok(rows);
    }

    let window = |part: &str| Kernel::window(weights, &format!("{name}.residual.{part}"));
    let label = |part: &str| format!("{name}.residual.{part}");
    let slim = network.dense_kernel(&label("conv1"), &window("conv1")?, rows, keep)?;
    let slim = calm(network, "residual.norm1", slim, Activation::Gelu)?;
    let source = (slim, grid);
    let seen = network.picture_conv(
        &label("conv2"),
        &window("conv2")?,
        source,
        Pace::Every,
        keep,
    )?;
    let seen = calm(network, "residual.norm2", seen, Activation::Gelu)?;
    let full = network.dense_kernel(&label("conv3"), &window("conv3")?, seen, keep)?;
    let full = calm(network, "residual.norm3", full, keep)?;
    network.add(&label("end"), rows, full)
}
