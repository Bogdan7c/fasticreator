//! Увидеть кадр: DINOv2. Каждая плитка смотрит на все остальные, слой за слоем.
use super::model::{TILE, Tiles};
use crate::{
    attention::Gaze,
    error::Result,
    kernel::Kernel,
    layers::Activation,
    network::{NetworkBuilder, TensorId},
    picture::{Lens, Pace},
    stretch::stretched,
    transformer::{Attention, HEAD, PICTURE_EPSILON},
    weights::Weights,
};

const BODY: &str = "encoder.backbone";
/// Добавка к размеру новой сетки мест. Она осталась от первой программы DINO, и веса учили с ней.
const EXTRA: f64 = 0.1;

/// Признаки кадра после нескольких слоёв и свёртка, с которой каждые уходят дальше.
pub(super) type Seen = Vec<(TensorId, Kernel)>;

pub(super) fn see<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    picture: TensorId,
    tiles: Tiles,
) -> Result<Seen> {
    let mut rows = cut(network, weights, picture, tiles)?;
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
        rows = block(network, weights, &format!("{BODY}.blocks.{layer}"), rows)?;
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

/// Режет кадр на плитки, прибавляет каждой её место и ставит в конец общую метку.
fn cut<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    picture: TensorId,
    tiles: Tiles,
) -> Result<TensorId> {
    let name = format!("{BODY}.patch_embed.proj");
    let kernel = Kernel::window(weights, &name)?;
    let lens = Lens::plain(Pace::Tile, Activation::Keep);
    if kernel.side != TILE {
        return Err(network.error(format!("плитка {}, а не {TILE}", kernel.side)));
    }
    let cut = network.picture_conv_by(&name, &kernel, (picture, tiles.picture()), lens)?;
    let width = kernel.outputs;
    let ([_, places, channels], known) = weights.floats::<3>(&format!("{BODY}.pos_embed"))?;
    let ([_, marks, _], mark) = weights.floats::<3>(&format!("{BODY}.cls_token"))?;
    // Первое место таблицы — у метки, остальные складываются в квадрат.
    let side = places.saturating_sub(1).isqrt();
    if channels != width || marks != 1 || side == 0 || side * side + 1 != places {
        return Err(network.error(format!("мест {places} по {channels} чисел")));
    }
    let (first, rest) = known.split_at(width as usize);
    let mut table = stretched(rest, side, width, tiles.grid(), EXTRA);
    table.extend(mark.iter().zip(first).map(|(mark, place)| mark + place));
    network.append_table("relief.places", cut, &table)
}

fn block<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    rows: TensorId,
) -> Result<TensorId> {
    let keep = Activation::Keep;
    let calm = |network: &mut NetworkBuilder<'w>, part: &str, rows| {
        network.layer_norm_with(
            weights,
            &format!("{name}.{part}"),
            rows,
            PICTURE_EPSILON,
            keep,
        )
    };
    // Ответ слоя перед сложением умножается на свои числа: они уходят прямо в веса.
    let scaled = |part: &str, scale: &str| -> Result<Kernel> {
        let mut kernel = Kernel::dense(weights, &format!("{name}.{part}"))?;
        let (_, scale) = weights.floats::<1>(&format!("{name}.{scale}.gamma"))?;
        kernel.stretch(&scale);
        Ok(kernel)
    };
    let near = calm(network, "norm1", rows)?;
    let asked = Kernel::dense(weights, &format!("{name}.attn.qkv"))?;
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
    let shape = network.shape(rows);
    let gaze = Gaze {
        head: HEAD,
        asking: 0..shape.places,
        answering: shape.places,
        open: None,
    };
    let answer = network.tensor(shape);
    network.attend(&format!("{name}.attend"), parts, &gaze, answer)?;
    let mixed = scaled("attn.proj", "ls1")?;
    let mixed = network.dense_kernel(&format!("{name}.mix"), &mixed, answer, keep)?;
    let rows = network.add(&format!("{name}.join"), rows, mixed)?;

    network.new_portion();
    let near = calm(network, "norm2", rows)?;
    let wide = Kernel::dense(weights, &format!("{name}.mlp.fc1"))?;
    let wide = network.dense_kernel(&format!("{name}.wide"), &wide, near, Activation::Gelu)?;
    let narrow = scaled("mlp.fc2", "ls2")?;
    let narrow = network.dense_kernel(&format!("{name}.narrow"), &narrow, wide, keep)?;
    network.add(&format!("{name}.end"), rows, narrow)
}
