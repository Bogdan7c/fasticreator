//! Вылепить рельеф: признаки плиток четырежды растут вдвое, и на каждой ступени свёртки уточняют
//! их. Сначала это делает общая шея, потом три головы: наклон, место в пространстве и видимость.
//!
//! Последнее увеличение в исходной программе даёт картинку, в которой точек вчетверо больше, чем
//! нам нужно. Все слои после него складываются в одну свёртку, и считается лишь каждая вторая
//! точка — с теми же числами.
use super::see::Seen;
use crate::{
    error::Result,
    kernel::Kernel,
    layers::{Activation, number},
    network::{Binding, Element, NetworkBuilder, Operation, Shape, TensorId},
    picture::{Beyond, Grid, Lens, Pace, Slopes},
    weights::Weights,
};

/// Ступеней, на каждой картинка вдвое больше прошлой. Последняя складывается в ответ.
const LEVELS: usize = 5;
const LAST: usize = LEVELS - 1;
/// Чисел в ответе на точку: наклон и видимость, место и пустое число.
pub(super) const ANSWER: u32 = 8;

/// Ступень: числа и размер картинки.
type Level = (TensorId, Grid);

pub(super) fn mould<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    seen: Seen,
    tiles: Grid,
) -> Result<(TensorId, Grid)> {
    let slopes = SlopesOf { tiles };
    let neck = neck(network, weights, seen, &slopes)?;
    let mut parts = [neck[0].0; 3];
    for (part, name) in parts
        .iter_mut()
        .zip(["normal_head", "points_head", "mask_head"])
    {
        *part = head(network, weights, name, &neck, &slopes)?;
    }
    let (_, grid) = neck[LAST - 1];
    network.new_portion();
    Ok((answer(network, parts, grid), grid))
}

/// Где на картинке каждая точка: эти два числа сеть получает на каждой ступени.
struct SlopesOf {
    tiles: Grid,
}

impl SlopesOf {
    /// Точка ступени `level`, если считать каждую `stride`-ю.
    fn at(&self, level: usize, stride: u32) -> Slopes {
        // Половина диагонали кадра — единица, середина — ноль. Плитки почти квадратные, поэтому
        // форма кадра берётся по ним.
        let [width, height] = [self.tiles.width, self.tiles.height].map(f64::from);
        let half = width.hypot(height);
        let side = |tiles: f64| {
            let points = tiles * f64::from(1_u32 << level);
            let span = tiles / half;
            let first = span * (1.0 / points - 1.0);
            [first, span * 2.0 * f64::from(stride) / points].map(|number| number as f32)
        };
        Slopes {
            across: side(width),
            down: side(height),
        }
    }
}

fn neck<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    seen: Seen,
    slopes: &SlopesOf,
) -> Result<Vec<Level>> {
    let input = |level: usize| Kernel::window(weights, &format!("neck.input_blocks.{level}"));
    let first = input(0)?;
    // Последние два входа — место точки, остальные — признаки плитки.
    let own = first.inputs.saturating_sub(2);
    let mut rows = None;
    for (exit, (features, further)) in seen.into_iter().enumerate() {
        let label = format!("neck.exit.{exit}");
        let kernel = first.seeing(0..own)?.after(&further)?;
        let part = network.dense_kernel(&label, &kernel, features, Activation::Keep)?;
        rows = Some(match rows {
            None => part,
            Some(known) => network.add(&format!("{label}.join"), known, part)?,
        });
    }
    let rows = rows.ok_or_else(|| network.error("признаков нет"))?;
    let mut place = first.seeing(own..first.inputs)?;
    place.bias.clone_from(&first.bias);
    let rows = network.add_slopes("neck.places.0", rows, slopes.tiles, slopes.at(0, 1), &place)?;
    let mut levels = vec![(rows, slopes.tiles)];
    for level in 1..LAST {
        let before = levels[level - 1];
        let grown = Kernel::fourfold(weights, &format!("neck.resamplers.{}.0", level - 1))?;
        let label = format!("neck.places.{level}");
        let (rows, grid) = grow(network, weights, "neck", level, (before, grown), None)?;
        let rows = network.add_slopes(&label, rows, grid, slopes.at(level, 1), &input(level)?)?;
        levels.push((refine(network, weights, "neck", level, (rows, grid))?, grid));
    }
    Ok(levels)
}

fn head<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    neck: &[Level],
    slopes: &SlopesOf,
) -> Result<TensorId> {
    let input = |level: usize| Kernel::window(weights, &format!("{name}.input_blocks.{level}"));
    let mut rows = neck[0];
    for (level, (beside, _)) in neck.iter().enumerate().skip(1) {
        let mut grown = Kernel::fourfold(weights, &format!("{name}.resamplers.{}.0", level - 1))?;
        if level == 1 {
            grown = grown.after(&input(0)?)?;
        }
        let label = format!("{name}.beside.{level}");
        let beside = network.dense_kernel(&label, &input(level)?, *beside, Activation::Keep)?;
        rows = grow(network, weights, name, level, (rows, grown), Some(beside))?;
        rows.0 = refine(network, weights, name, level, rows)?;
    }
    finish(network, weights, name, (rows, neck[LAST - 1].0), slopes)
}

/// Увеличивает картинку вдвое и сразу сглаживает стыки.
fn grow<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    part: &str,
    level: usize,
    ((rows, grid), grown): (Level, Kernel),
    beside: Option<TensorId>,
) -> Result<Level> {
    let name = format!("{part}.resamplers.{}", level - 1);
    network.new_portion();
    let packed = network.dense_kernel(&format!("{name}.0"), &grown, rows, Activation::Keep)?;
    let smooth = Kernel::window(weights, &format!("{name}.1"))?;
    let lens = Lens {
        is_packed: true,
        beside,
        ..edged(Activation::Keep)
    };
    let rows = network.picture_conv_by(&format!("{name}.1"), &smooth, (packed, grid), lens)?;
    Ok((rows, grid.doubled()))
}

/// Блоки ступени: каждый прибавляет к картинке свою поправку.
fn refine<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    part: &str,
    level: usize,
    (mut rows, grid): Level,
) -> Result<TensorId> {
    let name = |block: usize| format!("{part}.res_blocks.{level}.{block}.layers");
    for name in (0..)
        .map(name)
        .take_while(|name| weights.has(&format!("{name}.2.weight")))
    {
        let mut layer = |number: u32, input, lens| {
            network.new_portion();
            let name = format!("{name}.{number}");
            let kernel = Kernel::window(weights, &name)?;
            network.picture_conv_by(&name, &kernel, (input, grid), lens)
        };
        let first = Lens {
            before: Activation::Relu,
            ..edged(Activation::Relu)
        };
        let second = Lens {
            beside: Some(rows),
            ..edged(Activation::Keep)
        };
        let near = layer(2, rows, first)?;
        rows = layer(5, near, second)?;
    }
    Ok(rows)
}

/// Последняя ступень и выход, сложенные вместе. Обе её части — своя картинка и картинка шеи —
/// растут одинаково, поэтому ответ — сумма двух свёрток и наклонной поправки на место точки.
fn finish<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    ((rows, grid), neck): (Level, TensorId),
    slopes: &SlopesOf,
) -> Result<TensorId> {
    let window = |name: String| Kernel::window(weights, &name);
    if weights.has(&format!("{name}.res_blocks.{LAST}.0.layers.2.weight")) {
        return Err(network.error(format!("{name}: на последней ступени есть блоки")));
    }
    // После увеличения стоит обычная свёртка, поэтому у неё первый номер, а не нулевой.
    let smooth = |part: &str| window(format!("{part}.resamplers.{}.1", LAST - 1));
    let output = window(format!("{name}.output_blocks.{LAST}"))?;
    let beside = output
        .clone()
        .without_bias()
        .after(&window(format!("{name}.input_blocks.{LAST}"))?)?;
    let own = output.after(&smooth(name)?)?.after_doubling()?.in_quads();
    let from_neck = beside.clone().without_bias().after(&smooth("neck")?)?;
    let from_neck = from_neck.after_doubling()?.in_quads();
    let place = beside.after(&window(format!("neck.input_blocks.{LAST}"))?)?;
    let lens = edged(Activation::Keep);
    network.new_portion();
    let label = format!("{name}.neck");
    let from_neck = network.picture_conv_by(&label, &from_neck, (neck, grid), lens)?;
    let lens = Lens {
        beside: Some(from_neck),
        ..lens
    };
    let sum = network.picture_conv_by(&format!("{name}.own"), &own, (rows, grid), lens)?;
    let label = format!("{name}.places");
    network.add_slopes(&label, sum, grid, slopes.at(LAST, 2), &place.in_quads())
}

/// Свёртки этой сети за краем картинки видят её крайнюю точку.
const fn edged(after: Activation) -> Lens {
    Lens {
        beyond: Beyond::Edge,
        ..Lens::plain(Pace::Every, after)
    }
}

/// Складывает ответы голов и переводит их в обычные величины.
fn answer(
    network: &mut NetworkBuilder<'_>,
    [normals, points, masks]: [TensorId; 3],
    grid: Grid,
) -> TensorId {
    let output = network.tensor(Shape {
        places: grid.places(),
        channels: ANSWER,
    });
    network.operation(Operation {
        label: "relief.answer".into(),
        body: include_str!("shaders/answer.wgsl"),
        constants: vec![("COUNT", number(grid.places()))],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("normals", Element::Float4, normals),
            Binding::reads("points", Element::Float4, points),
            Binding::reads("masks", Element::Float4, masks),
            Binding::writes("result", output),
        ],
        groups: grid.places().div_ceil(64),
    });
    output
}
