//! Нарисовать край. Признаки знают, что где, но грубо, по плитке. Они четыре раза увеличиваются вдвое и
//! каждый раз складываются с тем, что видно на самом кадре, всё подробнее.
use crate::{
    error::Result,
    kernel::Kernel,
    layers::Activation,
    network::{NetworkBuilder, TensorId},
    picture::{Grid, Pace},
    weights::Weights,
};

pub(super) fn draw(
    network: &mut NetworkBuilder<'_>,
    weights: &Weights<'_>,
    seen: TensorId,
    picture: TensorId,
    tiles: Grid,
) -> Result<TensorId> {
    let evened = |name: &str| {
        Kernel::evened_by(
            weights,
            &format!("{name}.conv"),
            &format!("{name}.batch_norm"),
        )
    };
    let relu = Activation::Relu;
    // Подробности кадра: сам кадр, потом вдвое, вчетверо и ввосьмеро меньше.
    network.new_portion();
    let mut details = vec![picture];
    let mut grid = Grid::square(tiles.width * super::model::TILE);
    for level in 0.. {
        let name = format!("decoder.convstream.convs.{level}");
        if !weights.has(&format!("{name}.conv.weight")) {
            break;
        }
        let last = details[details.len() - 1];
        details.push(network.picture_conv(
            &name,
            &evened(&name)?,
            (last, grid),
            Pace::Second,
            relu,
        )?);
        grid = grid.halved();
    }
    let (mut rough, mut grid) = (seen, tiles);
    for (level, detail) in details.into_iter().rev().enumerate() {
        network.new_portion();
        let name = format!("decoder.fusion_blocks.{level}.conv");
        rough = network.rise(&name, &evened(&name)?, (rough, grid), detail, relu)?;
        grid = grid.doubled();
    }
    network.new_portion();
    const HEAD: &str = "decoder.matting_head.matting_convs";
    let calm = Kernel::evened_by(weights, &format!("{HEAD}.0"), &format!("{HEAD}.1"))?;
    let calm = network.picture_conv("matte.head", &calm, (rough, grid), Pace::Every, relu)?;
    let share = Kernel::window(weights, &format!("{HEAD}.3"))?.in_quads();
    let once = Pace::Every;
    network.picture_conv(
        "matte.share",
        &share,
        (calm, grid),
        once,
        Activation::Sigmoid,
    )
}
