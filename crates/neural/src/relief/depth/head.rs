//! Нарисовать глубину. Признаки с четырёх выходов становятся картинками разной подробности, и от грубой к подробной
//! каждая поправляет предыдущую.
use super::super::model::{TILE, Tiles};
use super::see::EXITS;
use crate::{
    error::Result,
    kernel::Kernel,
    layers::Activation,
    layout::Axes,
    network::{NetworkBuilder, TensorId},
    picture::{Grid, Lens, Pace},
    weights::Weights,
};

const HEAD: &str = "model.head";
const FUSE: &str = "model.head.scratch";

/// Логарифм глубины и логарифм уверенности каждой точки кадра на входе сети.
pub(super) fn draw<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    exits: [TensorId; EXITS],
    tiles: Tiles,
) -> Result<TensorId> {
    let mut levels = Vec::with_capacity(EXITS);
    for (level, features) in exits.into_iter().enumerate() {
        levels.push(sized(network, weights, level, features, tiles)?);
    }
    let mut picture: Option<TensorId> = None;
    for level in (0..EXITS).rev() {
        let (beside, grid) = levels[level];
        // Самая подробная картинка растёт ещё вдвое, остальные — до размера следующей.
        let larger = level
            .checked_sub(1)
            .map_or(grid.doubled(), |next| levels[next].1);
        let name = format!("{FUSE}.refinenet{}", level + 1);
        let sum = match picture {
            None => beside,
            Some(before) => {
                let beside = refine(
                    network,
                    weights,
                    &format!("{name}.resConfUnit1"),
                    (beside, grid),
                )?;
                network.add(&format!("{name}.join"), before, beside)?
            }
        };
        let sum = refine(
            network,
            weights,
            &format!("{name}.resConfUnit2"),
            (sum, grid),
        )?;
        // В исходной программе этот слой стоит после увеличения, но точки он не смешивает, а их до него меньше.
        let output = format!("{name}.out_conv");
        let kernel = Kernel::window(weights, &output)?;
        let sum = network.dense_kernel(&output, &kernel, sum, Activation::Keep)?;
        picture = Some(network.enlarge(&format!("{name}.enlarge"), (sum, grid), larger)?);
    }
    let picture = picture.ok_or_else(|| network.error("признаков нет"))?;
    finish(network, weights, (picture, levels[0].1.doubled()), tiles)
}

/// Признаки одного выхода картинкой: первая вчетверо подробнее плиток, потом вдвое, как есть и вдвое грубее.
fn sized<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    level: usize,
    features: TensorId,
    tiles: Tiles,
) -> Result<(TensorId, Grid)> {
    let keep = Activation::Keep;
    let grid = tiles.grid();
    network.new_portion();
    let name = format!("{HEAD}.projects.{level}");
    let kernel = Kernel::window(weights, &name)?;
    let rows = network.dense_kernel(&name, &kernel, features, keep)?;
    let axes = axes(grid, kernel.outputs, tiles);
    let rows = network.add_axes(&format!("{HEAD}.places.{level}"), (rows, grid), &axes)?;

    let resize = format!("{HEAD}.resize_layers.{level}");
    let even = Kernel::window(weights, &format!("{FUSE}.layer{}_rn", level + 1))?;
    let label = format!("{FUSE}.layer{}_rn", level + 1);
    let plain = Lens::plain(Pace::Every, keep);
    let (rows, grid, lens) = match level {
        // Точка становится квадратом: свёртка сразу видит его, большой картинки в памяти нет.
        0 | 1 => {
            let spread = Kernel::spread(weights, &resize)?;
            let packed = (spread.outputs / kernel.outputs).isqrt();
            let rows = network.dense_kernel(&resize, &spread, rows, keep)?;
            (rows, grid, Lens { packed, ..plain })
        }
        3 => {
            let half = Kernel::window(weights, &resize)?;
            let rows = network.picture_conv(&resize, &half, (rows, grid), Pace::Second, keep)?;
            (rows, grid.halved(), plain)
        }
        _ => (rows, grid, plain),
    };
    let rows = network.picture_conv_by(&label, &even, (rows, grid), lens)?;
    Ok((rows, grid.enlarged(lens.packed)))
}

/// Две свёртки, чей ответ прибавляется к картинке.
fn refine<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    (rows, grid): (TensorId, Grid),
) -> Result<TensorId> {
    let mut layer = |part: &str, input, lens| {
        network.new_portion();
        let name = format!("{name}.{part}");
        let kernel = Kernel::window(weights, &name)?;
        network.picture_conv_by(&name, &kernel, (input, grid), lens)
    };
    let first = Lens {
        before: Activation::Relu,
        ..Lens::plain(Pace::Every, Activation::Relu)
    };
    let near = layer("conv1", rows, first)?;
    let second = Lens {
        beside: Some(rows),
        ..Lens::plain(Pace::Every, Activation::Keep)
    };
    layer("conv2", near, second)
}

/// Последние слои: картинка дорастает до размера кадра на входе сети.
fn finish<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    (picture, grid): (TensorId, Grid),
    tiles: Tiles,
) -> Result<TensorId> {
    let window = |name: &str| Kernel::window(weights, name);
    network.new_portion();
    let name = format!("{FUSE}.output_conv1");
    let kernel = window(&name)?;
    let picture = network.picture_conv(
        &name,
        &kernel,
        (picture, grid),
        Pace::Every,
        Activation::Keep,
    )?;
    let whole = tiles.grid().enlarged(TILE);
    let picture = network.enlarge("relief.depth.whole", (picture, grid), whole)?;
    let axes = axes(whole, kernel.outputs, tiles);
    let picture = network.add_axes("relief.depth.places", (picture, whole), &axes)?;
    network.new_portion();
    let name = format!("{FUSE}.output_conv2.0");
    let kernel = window(&name)?;
    let picture = network.picture_conv(
        &name,
        &kernel,
        (picture, whole),
        Pace::Every,
        Activation::Relu,
    )?;
    let name = format!("{FUSE}.output_conv2.2");
    let kernel = window(&name)?.in_quads();
    network.dense_kernel(&name, &kernel, picture, Activation::Keep)
}

/// Место точки волнами разной частоты: синусы, потом косинусы.
fn axes(grid: Grid, channels: u32, tiles: Tiles) -> Axes {
    /// Насколько место слышно рядом с признаками.
    const LOUDNESS: f64 = 0.1;
    /// Самая медленная волна во столько раз медленнее самой быстрой.
    const SLOWEST: f64 = 100.0;
    let shape = tiles.grid();
    let half = f64::from(shape.width).hypot(f64::from(shape.height));
    let waves = channels / 4;
    let side = |points: u32, tiles: u32| -> Vec<f32> {
        // Половина диагонали кадра — единица, середина — ноль.
        let span = f64::from(tiles) / half;
        let numbers = (0..points).flat_map(|point| {
            let at = span * ((2.0 * f64::from(point) + 1.0) / f64::from(points) - 1.0);
            let angle = move |wave: u32| at / SLOWEST.powf(f64::from(wave) / f64::from(waves));
            let sines = (0..waves).map(move |wave| angle(wave).sin());
            sines.chain((0..waves).map(move |wave| angle(wave).cos()))
        });
        numbers.map(|number| (number * LOUDNESS) as f32).collect()
    };
    Axes {
        across: side(grid.width, shape.width),
        down: side(grid.height, shape.height),
    }
}
