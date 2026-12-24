//! Вспомнить: признаки кадра смотрят друг на друга и в память о предмете.
use super::{places::waves, sizes::Sizes};
use crate::{
    attention::{Gaze, Openness, Turning},
    error::Result,
    layers::{Activation, number},
    network::{Binding, Element, Network, NetworkBuilder, Operation, Shape, TensorId},
    transformer::Attention,
    weights::Weights,
};
use gpu::Gpu;
use std::sync::Arc;

/// Сколько примет предмета помнится: первая и пятнадцать последних.
pub(super) const POINTERS: u32 = 16;
/// Места кадра примешиваются к признакам с такой силой.
const PLACE_SHARE: f32 = 0.1;

pub(super) struct Recall {
    pub(super) network: Arc<Network>,
    /// Мелкие признаки кадра.
    pub(super) seen: TensorId,
    /// Память о кадрах: сколько кадров, столько и кусков подряд.
    pub(super) memories: TensorId,
    /// Приметы предмета.
    pub(super) pointers: TensorId,
    /// Возраст каждого куска памяти (меньше нуля — пусто) и сколько примет известно.
    pub(super) ages: TensorId,
    /// Признаки, в которых уже учтено всё, что помнится о предмете.
    pub(super) recalled: TensorId,
}

impl Recall {
    pub(super) fn build(gpu: &Gpu, weights: &Weights<'_>, sizes: Sizes) -> Result<Self> {
        let mut network = NetworkBuilder::new("follow.recall", 1);
        let Sizes { width, memory, .. } = sizes;
        let seen = network.tensor(Shape {
            places: sizes.coarse().places(),
            channels: width,
        });
        let memories = network.tensor(Shape {
            places: sizes.frames * sizes.kept(),
            channels: memory,
        });
        let pointers = network.tensor(Shape {
            places: POINTERS * sizes.pieces(),
            channels: memory,
        });
        let ages = network.tensor(Shape::flat(sizes.frames + 1));
        let kept = place_memories(&mut network, weights, sizes, [memories, pointers, ages])?;

        let mut places = waves(sizes.coarse().width, width);
        places.iter_mut().for_each(|place| *place *= PLACE_SHARE);
        let mut rows = network.add_table("follow.recall.places", seen, &places)?;
        for layer in (0..)
            .map(|layer| format!("memory_attention.layers.{layer}"))
            .take_while(|name| weights.has(&format!("{name}.layer_norm1.weight")))
        {
            rows = look_around(&mut network, weights, &layer, rows, sizes)?;
            // Каждое внимание — десяток миллисекунд: между ними видеокарту можно уступить.
            network.new_portion();
            rows = look_back(&mut network, weights, &layer, rows, &kept, sizes)?;
            let calm = format!("{layer}.layer_norm3");
            let calm = network.layer_norm(weights, &calm, rows, Activation::Keep)?;
            let mut part = |part: &str, input, activation| {
                network.dense(weights, &format!("{layer}.mlp.{part}"), input, activation)
            };
            let wide = part("up_proj", calm, Activation::Relu)?;
            let narrow = part("down_proj", wide, Activation::Keep)?;
            rows = network.add(&format!("{layer}.mlp.join"), rows, narrow)?;
            network.new_portion();
        }
        let name = "memory_attention.layer_norm";
        let recalled = network.layer_norm(weights, name, rows, Activation::Keep)?;
        Ok(Self {
            network: Arc::new(network.finish(gpu)?),
            seen,
            memories,
            pointers,
            ages,
            recalled,
        })
    }
}

/// Память, разложенная для внимания.
struct Kept {
    /// Сами воспоминания: их внимание и отдаёт.
    values: TensorId,
    /// Они же с местом и возрастом: по ним внимание ищет.
    keys: TensorId,
    ages: TensorId,
}

fn place_memories(
    network: &mut NetworkBuilder<'_>,
    weights: &Weights<'_>,
    sizes: Sizes,
    [memories, pointers, ages]: [TensorId; 3],
) -> Result<Kept> {
    let shape = Shape {
        places: network.shape(memories).places + network.shape(pointers).places,
        channels: sizes.memory,
    };
    // У мест, которые смотрели на весь кадр, своего места нет.
    let mut places = vec![0.0; (sizes.free * sizes.memory) as usize];
    places.extend(waves(sizes.tied, sizes.memory));
    let places = network.table(&places);
    let (_, by_age) = weights.floats::<4>("memory_temporal_positional_encoding")?;
    let by_age = network.table(&by_age);
    let [values, keys] = [network.tensor(shape), network.tensor(shape)];
    let count = shape.width() / 4;
    network.operation(Operation {
        label: "follow.recall.memories".into(),
        body: include_str!("shaders/memories.wgsl"),
        constants: vec![
            ("LANES", number(sizes.memory / 4)),
            ("KEPT", number(sizes.kept())),
            ("FRAMES", number(sizes.frames)),
            ("COUNT", number(count)),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("memories", Element::Float4, memories),
            Binding::reads("pointers", Element::Float4, pointers),
            Binding::reads("ages", Element::Float, ages),
            Binding::constant("places", Element::Float4, places),
            Binding::constant("by_age", Element::Float4, by_age),
            Binding::writes("plain", values),
            Binding::writes("placed", keys),
        ],
        groups: count.div_ceil(64),
    });
    Ok(Kept { values, keys, ages })
}

/// Точки кадра смотрят друг на друга.
fn look_around<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    layer: &str,
    rows: TensorId,
    sizes: Sizes,
) -> Result<TensorId> {
    let name = format!("{layer}.self_attn");
    let calm = format!("{layer}.layer_norm1");
    let calm = network.layer_norm(weights, &calm, rows, Activation::Keep)?;
    let mut parts = network.ask(weights, &name, calm)?;
    let side = sizes.coarse().width;
    let seat = format!("vec3u(place % {side}u, place / {side}u, 1u)");
    let turning = turning(side, &seat);
    parts.queries = network.turn(&format!("{name}.q_turn"), parts.queries, turning)?;
    parts.keys = network.turn(&format!("{name}.k_turn"), parts.keys, turning)?;
    let gaze = Gaze {
        head: sizes.width,
        asking: 0..sizes.coarse().places(),
        answering: sizes.coarse().places(),
        open: None,
    };
    answer(network, weights, &name, parts, &gaze, rows)
}

/// Точки кадра смотрят в память.
fn look_back<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    layer: &str,
    rows: TensorId,
    kept: &Kept,
    sizes: Sizes,
) -> Result<TensorId> {
    let name = format!("{layer}.cross_attn_image");
    let calm = format!("{layer}.layer_norm2");
    let calm = network.layer_norm(weights, &calm, rows, Activation::Keep)?;
    let mut part = |part: &str, input| {
        network.dense(weights, &format!("{name}.{part}"), input, Activation::Keep)
    };
    let queries = part("q_proj", calm)?;
    let keys = part("k_proj", kept.keys)?;
    let values = part("v_proj", kept.values)?;
    let side = sizes.coarse().width;
    let seat = format!("vec3u(place % {side}u, place / {side}u, 1u)");
    let queries = network.turn(&format!("{name}.q_turn"), queries, turning(side, &seat))?;
    // Своё место есть только у второй части памяти о кадре; у примет предмета его нет.
    let Sizes { free, tied, .. } = sizes;
    let (span, spatial) = (sizes.kept(), sizes.frames * sizes.kept());
    let own = format!("(max(place % {span}u, {free}u) - {free}u)");
    let seat = format!(
        "vec3u({own} % {tied}u, {own} / {tied}u, \
         select(0u, 1u, place < {spatial}u && place % {span}u >= {free}u))"
    );
    let keys = network.turn(&format!("{name}.k_turn"), keys, turning(tied, &seat))?;
    let (frames, pieces) = (sizes.frames, sizes.pieces());
    let gaze = Gaze {
        head: sizes.width,
        asking: 0..sizes.coarse().places(),
        answering: network.shape(keys).places,
        open: Some(Openness {
            state: kept.ages,
            rule: format!(
                "select(f32((max(key, {spatial}u) - {spatial}u) / {pieces}u) \
                 < state[state_start + {frames}u], \
                 state[state_start + min(key / {span}u, {frames}u - 1u)] >= 0.0, \
                 key < {spatial}u)"
            ),
        }),
    };
    let parts = Attention {
        queries,
        keys,
        values,
    };
    answer(network, weights, &name, parts, &gaze, rows)
}

/// Внимание, смешивание ответа и сложение с прежними рядами.
fn answer<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    parts: Attention,
    gaze: &Gaze,
    rows: TensorId,
) -> Result<TensorId> {
    let shape = network.shape(parts.queries);
    let found = network.tensor(shape);
    network.attend(name, parts, gaze, found)?;
    let mixed = format!("{name}.o_proj");
    let mixed = network.dense(weights, &mixed, found, Activation::Keep)?;
    network.add(&format!("{name}.join"), rows, mixed)
}

/// Поворот мест памяти: первая половина чисел — по столбцу, вторая — по строке.
const fn turning(side: u32, seat: &str) -> Turning<'_> {
    Turning {
        seat,
        slowest: 10_000.0,
        side,
    }
}
