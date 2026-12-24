//! Увидеть кадр: RepViT-M1 и сборка признаков трёх размеров.
use super::sizes::Sizes;
use crate::{
    error::Result,
    kernel::Kernel,
    layers::Activation,
    network::{Network, NetworkBuilder, Shape, TensorId},
    picture::{Grid, Pace},
    weights::Weights,
};
use gpu::Gpu;
use std::sync::Arc;

const BODY: &str = "vision_encoder.backbone.timm_model";
/// Ступеней, на каждой следующей картинка вдвое меньше.
const STAGES: usize = 4;
/// Столько блоков считаются одной порцией: посреди неё видеокарту не отнять.
const BLOCKS_IN_PORTION: usize = 4;

pub(super) struct Image {
    pub(super) network: Arc<Network>,
    /// Точки кадра: красный, зелёный, синий и пустой канал, уже приведённые к привычной сети
    /// яркости.
    pub(super) picture: TensorId,
    pub(super) seen: Seen,
    /// Мелкие признаки для кадра, до которого вспоминать нечего.
    pub(super) fresh: TensorId,
}

/// Признаки кадра.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen {
    pub(super) fine: TensorId,
    pub(super) middle: TensorId,
    pub(super) coarse: TensorId,
}

impl Image {
    pub(super) fn build(gpu: &Gpu, weights: &Weights<'_>, sizes: Sizes) -> Result<Self> {
        let mut network = NetworkBuilder::new("follow.image", 1);
        let grid = Grid::square(sizes.picture);
        let picture = network.tensor(Shape {
            places: grid.places(),
            channels: 4,
        });
        let stages = stages(&mut network, weights, (picture, grid))?;
        let seen = gather(&mut network, weights, stages, sizes)?;
        let (_, nothing) = weights.floats::<3>("no_memory_embedding")?;
        let fresh = network.add_table("follow.fresh", seen.coarse, &nothing)?;
        for answer in [seen.fine, seen.middle, seen.coarse] {
            network.answer(answer);
        }
        Ok(Self {
            network: Arc::new(network.finish(gpu)?),
            picture,
            seen,
            fresh,
        })
    }
}

/// Признаки после каждой ступени.
fn stages<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    (picture, grid): (TensorId, Grid),
) -> Result<[(TensorId, Grid); STAGES]> {
    let mut stem = |name: &str, (input, grid): (TensorId, Grid), activation| -> Result<_> {
        let name = format!("{BODY}.stem.{name}");
        let kernel = Kernel::evened(weights, &name)?;
        let output =
            network.picture_conv(&name, &kernel, (input, grid), Pace::Second, activation)?;
        Ok((output, grid.halved()))
    };
    let near = stem("conv1", (picture, grid), Activation::Gelu)?;
    let mut rows = stem("conv2", near, Activation::Keep)?;
    let mut after = [rows; STAGES];
    let mut blocks = 0;
    for (stage, after) in after.iter_mut().enumerate() {
        if stage > 0 {
            network.new_portion();
            rows = shrink(
                network,
                weights,
                &format!("{BODY}.stages_{stage}.downsample"),
                rows,
            )?;
        }
        let name = |block: usize| format!("{BODY}.stages_{stage}.blocks.{block}");
        let known = (0..).map(name);
        for name in
            known.take_while(|name| weights.has(&format!("{name}.token_mixer.conv.c.weight")))
        {
            blocks += 1;
            if blocks % BLOCKS_IN_PORTION == 0 {
                network.new_portion();
            }
            rows.0 = block(network, weights, &name, rows)?;
        }
        *after = rows;
    }
    network.new_portion();
    Ok(after)
}

/// Переход к ступени вдвое меньше.
fn shrink<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    rows: (TensorId, Grid),
) -> Result<(TensorId, Grid)> {
    let near = block(network, weights, &format!("{name}.pre_block"), rows)?;
    let part = format!("{name}.spatial_downsample");
    let kernel = Kernel::evened(weights, &part)?;
    let input = (near, rows.1);
    let small = network.picture_conv(&part, &kernel, input, Pace::Second, Activation::Keep)?;
    let part = format!("{name}.channel_downsample");
    let kernel = Kernel::evened(weights, &part)?;
    let wide = network.dense_kernel(&part, &kernel, small, Activation::Keep)?;
    let mixed = mix_channels(network, weights, &format!("{name}.ffn"), wide)?;
    Ok((mixed, rows.1.halved()))
}

/// Блок: каждая точка смотрит на соседей, потом перемешивает свои каналы.
fn block<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    rows: (TensorId, Grid),
) -> Result<TensorId> {
    let part = format!("{name}.token_mixer");
    // При обучении это были три пути рядом: окно, точка и сам вход.
    let mut kernel = Kernel::evened(weights, &format!("{part}.conv"))?;
    kernel.join_point(&Kernel::evened(weights, &format!("{part}.conv1"))?)?;
    kernel.join_input();
    let mut near = network.picture_conv(&part, &kernel, rows, Pace::Every, Activation::Keep)?;
    let part = format!("{name}.se");
    if weights.has(&format!("{part}.fc1.weight")) {
        let narrow = Kernel::window(weights, &format!("{part}.fc1"))?;
        let wide = Kernel::window(weights, &format!("{part}.fc2"))?;
        near = network.weigh_channels(&part, [&narrow, &wide], near)?;
    }
    mix_channels(network, weights, &format!("{name}.channel_mixer"), near)
}

fn mix_channels<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    rows: TensorId,
) -> Result<TensorId> {
    let mut part = |part: &str, input, activation| {
        let name = format!("{name}.{part}");
        network.dense_kernel(&name, &Kernel::evened(weights, &name)?, input, activation)
    };
    let wide = part("conv1", rows, Activation::Gelu)?;
    let narrow = part("conv2", wide, Activation::Keep)?;
    network.add(&format!("{name}.join"), rows, narrow)
}

/// Собирает из ступеней признаки трёх размеров.
fn gather<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    [fine, middle, coarse, last]: [(TensorId, Grid); STAGES],
    sizes: Sizes,
) -> Result<Seen> {
    // Свёртки шеи пронумерованы от мелкой ступени к подробной.
    let neck =
        |number: usize| Kernel::window(weights, &format!("vision_encoder.neck.convs.{number}"));
    // Подробные признаки нужны только при решении, а там их сразу сужают: два слоя подряд
    // складываются в один, и широкая картинка между ними не нужна.
    let narrowed = |name: &str, number: usize| {
        Kernel::window(weights, &format!("mask_decoder.{name}"))?.after(&neck(number)?)
    };
    let keep = Activation::Keep;
    let fine = network.dense_kernel("follow.fine", &narrowed("conv_s0", 3)?, fine.0, keep)?;
    let middle = network.dense_kernel("follow.middle", &narrowed("conv_s1", 2)?, middle.0, keep)?;
    let own = network.dense_kernel("follow.coarse", &neck(1)?, coarse.0, keep)?;
    let from_last = network.dense_kernel("follow.last", &neck(0)?, last.0, keep)?;
    let coarse = network.double("follow.join", (from_last, last.1), own, keep)?;
    if network.shape(coarse).places != sizes.coarse().places() {
        return Err(network.error("признаки не того размера"));
    }
    Ok(Seen {
        fine,
        middle,
        coarse,
    })
}
