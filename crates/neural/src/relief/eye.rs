//! Глаз обеих сетей: DINOv2. Кадр режется на плитки, и каждая плитка смотрит на все остальные, слой за слоем.
//!
//! Общая метка кадра здесь стоит последней, а не первой, как в исходных программах: так плитки начинаются с нуля.
//! На ответ это не влияет, вниманию порядок мест безразличен.
use super::model::{TILE, Tiles};
use crate::{
    attention::{Gaze, Turning},
    error::Result,
    kernel::Kernel,
    layers::Activation,
    network::{NetworkBuilder, Shape, TensorId},
    picture::{Lens, Pace},
    stretch::stretched,
    transformer::{Attention, EPSILON, HEAD, PICTURE_EPSILON},
    weights::Weights,
};

/// Добавка к размеру новой сетки мест. Она осталась от первой программы DINO, и веса учили с ней.
const EXTRA: f64 = 0.1;

/// Режет кадр на плитки, прибавляет каждой её место и ставит в конец общую метку. `body` — имя глаза в файле весов.
pub(super) fn cut<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    body: &str,
    picture: TensorId,
    tiles: Tiles,
) -> Result<TensorId> {
    let name = format!("{body}.patch_embed.proj");
    let kernel = Kernel::window(weights, &name)?;
    let lens = Lens::plain(Pace::Tile, Activation::Keep);
    if kernel.side != TILE {
        return Err(network.error(format!("плитка {}, а не {TILE}", kernel.side)));
    }
    let cut = network.picture_conv_by(&name, &kernel, (picture, tiles.picture()), lens)?;
    let width = kernel.outputs;
    let ([_, places, channels], known) = weights.floats::<3>(&format!("{body}.pos_embed"))?;
    let ([_, marks, _], mark) = weights.floats::<3>(&format!("{body}.cls_token"))?;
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

/// Один слой: места смотрят друг на друга, потом каждое думает само. `turning` — если запросы и ключи выравнивают и
/// поворачивают по месту.
pub(super) fn block<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    rows: TensorId,
    turning: Option<Turning<'_>>,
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
        // Значения не поворачивают, и порядок их чисел менять нельзя.
        let own = if turning.is_some() && label != "values" {
            own.reordered(neighbours)
        } else {
            own
        };
        network.dense_kernel(&format!("{name}.{label}"), &own, near, keep)
    };
    let mut parts = Attention {
        queries: part("queries", 0)?,
        keys: part("keys", 1)?,
        values: part("values", 2)?,
    };
    if let Some(turning) = turning {
        let mut place = |rows, part| placed(network, weights, name, (rows, part), turning);
        parts.queries = place(parts.queries, "q")?;
        parts.keys = place(parts.keys, "k")?;
    }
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

/// Числа головы в порядке, где вместе поворачиваемые стоят рядом. В исходной программе у каждой половины головы
/// сначала идут первые числа всех пар, потом вторые. Вниманию порядок безразличен, лишь бы у запросов и ключей он был один.
const fn neighbours(place: usize) -> usize {
    const HALF: usize = HEAD as usize / 2;
    let (start, own) = (place - place % HALF, place % HALF);
    start + own / 2 + own % 2 * (HALF / 2)
}

/// Выравнивает числа каждой головы и поворачивает их по месту.
fn placed<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    (rows, part): (TensorId, &str),
    turning: Turning<'_>,
) -> Result<TensorId> {
    let shape = network.shape(rows);
    let norm = format!("{name}.attn.{part}_norm");
    let mut table = |kind: &str| -> Result<_> {
        let (_, known) = weights.floats::<1>(&format!("{norm}.{kind}"))?;
        if known.len() != HEAD as usize {
            return Err(network.error(format!("{norm}: чисел {}", known.len())));
        }
        let ordered: Vec<f32> = (0..known.len()).map(|at| known[neighbours(at)]).collect();
        Ok(network.table(&ordered))
    };
    let even = [table("weight")?, table("bias")?];
    // Каждая голова — своё место: выравнивание и поворот у голов одинаковые.
    let heads = Shape {
        places: shape.width() / HEAD,
        channels: HEAD,
    };
    let rows = network.reshape(rows, heads)?;
    let rows = network.layer_norm_by(&norm, rows, even, EPSILON, Activation::Keep)?;
    let rows = network.turn(&format!("{name}.{part}_turn"), rows, turning)?;
    network.reshape(rows, shape)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turned_pairs_stand_together() {
        let order: Vec<usize> = (0..HEAD as usize).map(neighbours).collect();
        assert_eq!(order[..4], [0, 16, 1, 17]);
        assert_eq!(order[32..36], [32, 48, 33, 49]);
        let mut all = order;
        all.sort_unstable();
        assert!(all.iter().copied().eq(0..HEAD as usize), "числа потерялись");
    }
}
