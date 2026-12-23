//! Запомнить кадр вместе с найденным предметом и сжать это до пары сотен мест.
use super::{places::waves, sizes::Sizes};
use crate::{
    attention::Gaze,
    error::Result,
    kernel::Kernel,
    layers::{Activation, number},
    network::{Binding, Element, Network, NetworkBuilder, Operation, Shape, TensorId},
    picture::Pace,
    transformer::{Attention, PICTURE_EPSILON},
    weights::Weights,
};
use gpu::Gpu;
use std::{ops::Range, sync::Arc};

/// Во сколько раз предмет увеличивается, прежде чем его запомнить: до размера кадра.
const LARGER: u32 = 4;
const ENCODER: &str = "memory_encoder";
const SQUEEZER: &str = "spatial_perceiver";

pub(super) struct Remember {
    pub(super) network: Arc<Network>,
    /// Мелкие признаки кадра, как их увидела сеть.
    pub(super) seen: TensorId,
    pub(super) shape: TensorId,
    /// Больше половины — предмет указал человек: край резкий, без «может быть».
    pub(super) is_told: TensorId,
    pub(super) memory: TensorId,
}

impl Remember {
    pub(super) fn build(gpu: &Gpu, weights: &Weights<'_>, sizes: Sizes) -> Result<Self> {
        let mut network = NetworkBuilder::new("follow.remember", 1);
        let seen = network.tensor(Shape {
            places: sizes.coarse().places(),
            channels: sizes.width,
        });
        let shape = network.tensor(Shape {
            places: sizes.fine().places(),
            channels: 1,
        });
        let is_told = network.tensor(Shape::flat(1));
        let marks = shrink_shape(&mut network, weights, [shape, is_told], sizes)?;
        let name = format!("{ENCODER}.feature_projection");
        let kernel = Kernel::window(weights, &name)?;
        let own = network.dense_kernel(&name, &kernel, seen, Activation::Keep)?;
        let mut rows = network.add("follow.remember.join", own, marks)?;
        network.new_portion();
        for name in (0..)
            .map(|layer| format!("{ENCODER}.memory_fuser.layers.{layer}"))
            .take_while(|name| weights.has(&format!("{name}.scale")))
        {
            rows = blend(&mut network, weights, &name, rows, sizes)?;
        }
        let name = format!("{ENCODER}.projection");
        let kernel = Kernel::window(weights, &name)?;
        let rows = network.dense_kernel(&name, &kernel, rows, Activation::Keep)?;
        network.new_portion();
        let memory = squeeze(&mut network, weights, rows, sizes)?;
        Ok(Self {
            network: Arc::new(network.finish(gpu)?),
            seen,
            shape,
            is_told,
            memory,
        })
    }
}

/// Предмет размером с кадр → картинка размером с мелкие признаки.
fn shrink_shape<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    [shape, is_told]: [TensorId; 2],
    sizes: Sizes,
) -> Result<TensorId> {
    let mut grid = sizes.fine().doubled().doubled();
    let mut rows = network.tensor(Shape {
        places: grid.places(),
        channels: 1,
    });
    network.operation(Operation {
        label: "follow.remember.enlarge".into(),
        body: include_str!("shaders/enlarge.wgsl"),
        constants: vec![
            ("SIDE", number(sizes.fine().width)),
            ("LARGER", number(LARGER)),
            ("COUNT", number(grid.places())),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("source", Element::Float, shape),
            Binding::reads("is_told", Element::Float, is_told),
            Binding::writes("result", rows),
        ],
        groups: grid.places().div_ceil(64),
    });
    let part = format!("{ENCODER}.mask_downsampler");
    for name in (0..)
        .map(|layer| format!("{part}.layers.{layer}"))
        .take_while(|name| weights.has(&format!("{name}.conv.weight")))
    {
        let kernel = Kernel::window(weights, &format!("{name}.conv"))?;
        let label = format!("{name}.conv");
        let keep = Activation::Keep;
        rows = network.picture_conv(&label, &kernel, (rows, grid), Pace::Second, keep)?;
        grid = grid.halved();
        let calm = format!("{name}.layer_norm");
        rows = network.layer_norm_with(weights, &calm, rows, PICTURE_EPSILON, Activation::Gelu)?;
    }
    let name = format!("{part}.final_conv");
    let kernel = Kernel::window(weights, &name)?;
    network.dense_kernel(&name, &kernel, rows, Activation::Keep)
}

/// Каждая точка смотрит на соседей и перемешивает каналы.
fn blend<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    rows: TensorId,
    sizes: Sizes,
) -> Result<TensorId> {
    let near = format!("{name}.depthwise_conv");
    let kernel = Kernel::window(weights, &near)?;
    let input = (rows, sizes.coarse());
    let near = network.picture_conv(&near, &kernel, input, Pace::Every, Activation::Keep)?;
    let calm = format!("{name}.layer_norm");
    let calm = network.layer_norm_with(weights, &calm, near, PICTURE_EPSILON, Activation::Keep)?;
    let wide = format!("{name}.pointwise_conv1");
    let wide = network.dense(weights, &wide, calm, Activation::Gelu)?;
    let narrow = format!("{name}.pointwise_conv2");
    let mut kernel = Kernel::dense(weights, &narrow)?;
    kernel.stretch(&weights.floats::<1>(&format!("{name}.scale"))?.1);
    let narrow = network.dense_kernel(&narrow, &kernel, wide, Activation::Keep)?;
    network.add(&format!("{name}.join"), rows, narrow)
}

/// Сжимает картинку: одни места памяти смотрят на весь кадр, другие — каждое на свой квадрат.
fn squeeze<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    picture: TensorId,
    sizes: Sizes,
) -> Result<TensorId> {
    let Sizes { memory, free, .. } = sizes;
    let mut first = weights.floats::<2>(&format!("{SQUEEZER}.latents_1d"))?.1;
    first.extend(weights.floats::<2>(&format!("{SQUEEZER}.latents_2d"))?.1);
    let first = network.table(&first);
    let shape = Shape {
        places: sizes.kept(),
        channels: memory,
    };
    let mut rows = network.begin_with("follow.squeeze.begin", first, shape);
    let places = waves(sizes.coarse().width, memory);
    let gaze = |asking: &Range<u32>, answering| Gaze {
        head: memory,
        asking: asking.clone(),
        answering,
        open: None,
    };
    let seen_places = sizes.coarse().places();
    let (free, tied) = (0..free, free..sizes.kept());
    let keep = Activation::Keep;
    for name in (0..)
        .map(|layer| format!("{SQUEEZER}.layers.{layer}"))
        .take_while(|name| weights.has(&format!("{name}.layer_norm_input.weight")))
    {
        // На кадр. Свободные места видят и то, где стоит точка; закреплённым это ни к чему.
        let part = format!("{name}.cross_attention");
        let calm =
            network.layer_norm(weights, &format!("{name}.layer_norm_latents"), rows, keep)?;
        let seen =
            network.layer_norm(weights, &format!("{name}.layer_norm_input"), picture, keep)?;
        let mut project = |projection: &str, input| {
            network.dense(weights, &format!("{part}.{projection}"), input, keep)
        };
        let own = Attention {
            queries: project("q_proj", calm)?,
            keys: project("k_proj", seen)?,
            values: project("v_proj", seen)?,
        };
        let placed = Attention {
            queries: own.queries,
            keys: network.add_table(&format!("{part}.k_places"), own.keys, &places)?,
            values: network.add_table(&format!("{part}.v_places"), own.values, &places)?,
        };
        let found = network.tensor(shape);
        network.attend(&part, placed, &gaze(&free, seen_places), found)?;
        let (side, across) = (sizes.coarse().width, sizes.tied);
        let window = side / across;
        let place = format!(
            "(query / {across}u * {window}u + number / {window}u) * {side}u \
             + query % {across}u * {window}u + number % {window}u"
        );
        let near = (window * window, place.as_str());
        let label = format!("{part}.near");
        network.attend_near(&label, own, &gaze(&tied, seen_places), near, found)?;
        let mixed = network.dense(weights, &format!("{part}.o_proj"), found, keep)?;
        rows = network.add(&format!("{part}.join"), rows, mixed)?;
        rows = think(network, weights, &format!("{name}.mlp"), rows)?;

        // Друг на друга. Закреплённое место видит только себя.
        let part = format!("{name}.self_attention");
        let calm = network.layer_norm(weights, &format!("{name}.layer_norm_self"), rows, keep)?;
        let own = network.ask(weights, &part, calm)?;
        let found = network.tensor(shape);
        network.attend(&part, own, &gaze(&free, free.end), found)?;
        let itself = format!("{}u + query", free.end);
        let near = (1, itself.as_str());
        let label = format!("{part}.near");
        network.attend_near(&label, own, &gaze(&tied, sizes.kept()), near, found)?;
        let mixed = network.dense(weights, &format!("{part}.o_proj"), found, keep)?;
        rows = network.add(&format!("{part}.join"), rows, mixed)?;
        rows = think(network, weights, &format!("{name}.self_mlp"), rows)?;
    }
    network.layer_norm(weights, &format!("{SQUEEZER}.layer_norm"), rows, keep)
}

fn think<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    rows: TensorId,
) -> Result<TensorId> {
    let keep = Activation::Keep;
    let calm = network.layer_norm(weights, &format!("{name}.layer_norm"), rows, keep)?;
    let wide = format!("{name}.up_proj");
    let wide = network.dense(weights, &wide, calm, Activation::Gelu)?;
    let narrow = network.dense(weights, &format!("{name}.down_proj"), wide, keep)?;
    network.add(&format!("{name}.join"), rows, narrow)
}
