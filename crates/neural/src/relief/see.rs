//! Признаки кадра для MoGe-2: их берут после нескольких слоёв через равные промежутки.
use super::{
    eye::{block, cut},
    model::Tiles,
};
use crate::{
    error::Result,
    kernel::Kernel,
    layers::Activation,
    network::{NetworkBuilder, TensorId},
    transformer::PICTURE_EPSILON,
    weights::Weights,
};

const BODY: &str = "encoder.backbone";

/// Признаки кадра после нескольких слоёв и свёртка, с которой каждые уходят дальше.
pub(super) type Seen = Vec<(TensorId, Kernel)>;

pub(super) fn see<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    picture: TensorId,
    tiles: Tiles,
) -> Result<Seen> {
    let mut rows = cut(network, weights, BODY, picture, tiles)?;
    let count =
        |name: &dyn Fn(usize) -> String| (0..).take_while(|n| weights.has(&name(*n))).count();
    let layers = count(&|layer| format!("{BODY}.blocks.{layer}.norm1.weight"));
    let exits = count(&|exit| format!("encoder.output_projections.{exit}.weight"));
    if exits == 0 || !layers.is_multiple_of(exits) {
        return Err(network.error(format!("слоёв {layers}, а выходов {exits}")));
    }
    // Признаки берут через равные промежутки, последние — после последнего слоя.
    let stride = layers / exits;
    let mut seen = Vec::with_capacity(exits);
    for layer in 0..layers {
        network.new_portion();
        rows = block(
            network,
            weights,
            &format!("{BODY}.blocks.{layer}"),
            rows,
            None,
        )?;
        if (layer + 1).is_multiple_of(stride) {
            let exit = seen.len();
            let label = format!("relief.exit.{exit}");
            // Общая метка нужна только самому вниманию.
            let own = network.take(&label, rows, 0, tiles.grid().places())?;
            let calm = network.layer_norm_with(
                weights,
                &format!("{BODY}.norm"),
                own,
                PICTURE_EPSILON,
                Activation::Keep,
            )?;
            let further = Kernel::window(weights, &format!("encoder.output_projections.{exit}"))?;
            seen.push((calm, further));
        }
    }
    Ok(seen)
}
