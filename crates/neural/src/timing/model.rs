//! Строение сети: wav2vec 2.0 с буквами на выходе. Имена весов — как в файлах Hugging Face.
//!
//! Первая часть, свёртки, слушает звук короткими кусками: её числа велики, и на все 30 секунд
//! разом ушли бы сотни мегабайт. Вторая, слои внимания, видит уже все 30 секунд.
use super::{FILES, HOP, ROWS, letters::Letters};
use crate::{
    error::Result,
    layers::{Activation, number},
    moments::{Moments, moments_together},
    network::{Binding, Element, Network, NetworkBuilder, Operation, Shape, TensorId},
    shelf::Model,
    transformer::Think,
    weights::{Weights, open_files},
};
use gpu::Gpu;
use std::{path::PathBuf, sync::Arc};

/// Сколько рядов даёт один кусок первой части.
pub(super) const CHUNK: u32 = 125;
/// Окно последнего ряда залезает на следующий: он считается, но ответ его неверен.
pub(super) const CHUNK_STEPS: u32 = CHUNK + 1;
/// Сколько чисел в ряду ответа: пусто, пробел, буквы текста, номер самой вероятной буквы и её
/// оценка.
pub(super) const COLUMNS: u32 = 256;
/// Свёртки: ширина окна и шаг. Вместе шаги дают [`HOP`].
const CONVOLUTIONS: [(u32, u32); 7] = [(10, 5), (3, 2), (3, 2), (3, 2), (3, 2), (2, 2), (2, 2)];
/// Одно вычисление окрестности ведёт столько выходов подряд, и все они из одной части каналов.
const TILE: u32 = 32;

/// Первая часть: звук → ряды по 20 мс.
pub(super) struct Front {
    pub(super) network: Arc<Network>,
    pub(super) sound: TensorId,
    pub(super) rows: TensorId,
}

/// Вторая часть: ряды → оценки букв.
pub(super) struct Body {
    pub(super) network: Arc<Network>,
    pub(super) rows: TensorId,
    /// Номера нужных букв; дальше [`COLUMNS`] сеть не смотрит.
    pub(super) wanted: TensorId,
    pub(super) scores: TensorId,
}

/// Модель, которая находит слова в звуке.
pub struct TimingModel {
    pub(super) letters: Letters,
    pub(super) front: Front,
    pub(super) body: Body,
}

impl TimingModel {
    /// Веса и буквы — содержимое [`FILES`].
    pub(super) fn build(gpu: &Gpu, [weights, letters]: [&[u8]; 2]) -> Result<Self> {
        let weights = Weights::read(weights)?;
        Ok(Self {
            letters: Letters::read(letters)?,
            front: front(gpu, &weights)?,
            body: body(gpu, &weights)?,
        })
    }
}

impl Model for TimingModel {
    /// Папка с файлами модели.
    type Key = PathBuf;

    fn load(gpu: &Gpu, folder: &PathBuf) -> Result<Self> {
        let files = open_files(folder, FILES)?;
        Self::build(gpu, files.each_ref().map(|file| &file[..]))
    }

    fn bytes(&self) -> u64 {
        self.front.network.bytes() + self.body.network.bytes()
    }

    fn is_held(&self) -> bool {
        Arc::strong_count(&self.front.network) > 1 || Arc::strong_count(&self.body.network) > 1
    }
}

fn front(gpu: &Gpu, weights: &Weights<'_>) -> Result<Front> {
    let mut network = NetworkBuilder::new("timing.front", CHUNK_STEPS);
    let sound = network.tensor(Shape::flat(HOP));
    let name = |layer: usize| format!("wav2vec2.feature_extractor.conv_layers.{layer}");
    let mut heard = first_convolution(&mut network, weights, &name(0), sound)?;
    for (layer, (window, stride)) in CONVOLUTIONS.into_iter().enumerate() {
        let name = name(layer);
        let shape = weights.shape(&format!("{name}.conv.weight"))?;
        if shape.last() != Some(&(window as usize)) {
            return Err(network.error(format!("{name}: веса {shape:?}, а окно {window}")));
        }
        if layer > 0 {
            let near = Moments { stride, before: 0 };
            let name = format!("{name}.conv");
            heard = network.moments(weights, &name, heard, near, Activation::Keep)?;
        }
        let name = format!("{name}.layer_norm");
        heard = network.layer_norm(weights, &name, heard, Activation::Gelu)?;
    }
    let part = "wav2vec2.feature_projection";
    let calm = network.layer_norm(
        weights,
        &format!("{part}.layer_norm"),
        heard,
        Activation::Keep,
    )?;
    let rows = network.dense(
        weights,
        &format!("{part}.projection"),
        calm,
        Activation::Keep,
    )?;
    Ok(Front {
        network: Arc::new(network.finish(gpu)?),
        sound,
        rows,
    })
}

/// Первая свёртка идёт прямо по отсчётам звука.
fn first_convolution<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    layer: &str,
    sound: TensorId,
) -> Result<TensorId> {
    let name = format!("{layer}.conv");
    let ([outputs, _, window], halves) = weights.get(&format!("{name}.weight"))?;
    let hop = CONVOLUTIONS[0].1;
    let wide = window.next_multiple_of(8);
    let frames = network.tensor(Shape {
        places: HOP / hop,
        channels: wide,
    });
    let count = network.steps() * HOP / hop;
    network.operation(Operation {
        label: format!("{name}.frames"),
        body: include_str!("shaders/frames.wgsl"),
        constants: vec![
            ("FRAMES", number(count)),
            ("WIDE", number(wide)),
            ("WINDOW", number(window)),
            ("HOP", number(hop)),
            ("SAMPLES", number(network.steps() * HOP)),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("sound", Element::Float, sound),
            Binding::writes("result", frames),
        ],
        groups: (count * wide).div_ceil(64),
    });
    let mut padded = Vec::with_capacity((outputs * wide * 2) as usize);
    for output in halves.chunks_exact(window as usize * 2) {
        padded.extend_from_slice(output);
        padded.resize(padded.len() + (wide - window) as usize * 2, 0);
    }
    let weight = network.constant(padded.into());
    let bias = network.bias(weights, &name, outputs)?;
    network.dense_by(
        &name,
        frames,
        (weight, [outputs, wide]),
        bias,
        Activation::Keep,
    )
}

fn body(gpu: &Gpu, weights: &Weights<'_>) -> Result<Body> {
    let mut network = NetworkBuilder::new("timing.body", ROWS);
    let shape = weights.shape("lm_head.weight")?;
    let [vocabulary, width] = shape[..] else {
        return Err(network.error(format!("lm_head.weight: размеры {shape:?}")));
    };
    let vocabulary = vocabulary as u32;
    let wanted = network.tensor(Shape::flat(1));
    let sounds = network.tensor(Shape::flat(width as u32));
    let mut rows = surroundings(&mut network, weights, sounds)?;
    let name = |layer: u32| format!("wav2vec2.encoder.layers.{layer}");
    let layers = (0..).map(name);
    let layers = layers.take_while(|name| weights.has(&format!("{name}.layer_norm.weight")));
    for name in layers {
        network.new_portion();
        let part = format!("{name}.attention");
        let calm = format!("{name}.layer_norm");
        let calm = network.layer_norm(weights, &calm, rows, Activation::Keep)?;
        let from = network.ask(weights, &part, calm)?;
        let answer = network.attend_all(&part, from)?;
        rows = network.join(weights, &part, rows, answer)?;
        let think = Think {
            calm: format!("{name}.final_layer_norm"),
            wide: format!("{name}.feed_forward.intermediate_dense"),
            narrow: format!("{name}.feed_forward.output_dense"),
        };
        rows = network.think(weights, &think, rows)?;
    }
    network.new_portion();
    let name = "wav2vec2.encoder.layer_norm";
    let calm = network.layer_norm(weights, name, rows, Activation::Keep)?;
    let all = network.dense(weights, "lm_head", calm, Activation::Keep)?;
    let scores = network.tensor(Shape::flat(COLUMNS));
    network.operation(Operation {
        label: "timing.choose".into(),
        body: include_str!("shaders/choose.wgsl"),
        constants: vec![
            ("VOCABULARY", number(vocabulary)),
            ("COLUMNS", number(COLUMNS)),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("scores", Element::Float, all),
            Binding::reads("wanted", Element::Float, wanted),
            Binding::writes("result", scores),
        ],
        groups: ROWS,
    });
    Ok(Body {
        network: Arc::new(network.finish(gpu)?),
        rows: sounds,
        wanted,
        scores,
    })
}

/// Подмешивает к ряду его окрестность: так слои внимания узнают, что за чем идёт.
fn surroundings<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    rows: TensorId,
) -> Result<TensorId> {
    let name = "wav2vec2.encoder.pos_conv_embed.conv";
    let shape = network.shape(rows);
    let width = shape.width();
    let part = format!("{name}.parametrizations.weight");
    let ([_, _, kernel], sizes) = weights.floats(&format!("{part}.original0"))?;
    let ([outputs, inputs, moments], mut directions) =
        weights.floats(&format!("{part}.original1"))?;
    if outputs != width || moments != kernel || !inputs.is_multiple_of(TILE) {
        return Err(network.error(format!("{name}: веса {outputs}×{inputs}×{moments}")));
    }
    // В файле направление и длина весов лежат порознь, по одной длине на каждый ряд окна.
    let mut lengths = vec![0f32; kernel as usize];
    for (place, value) in directions.iter().enumerate() {
        lengths[place % kernel as usize] += value * value;
    }
    for (place, value) in directions.iter_mut().enumerate() {
        let moment = place % kernel as usize;
        *value *= sizes[moment] / lengths[moment].sqrt();
    }
    let halves: Vec<u8> = directions
        .iter()
        .flat_map(|value| half::f16::from_f32(*value).to_le_bytes())
        .collect();
    let weight = network.constant(moments_together(&halves, inputs, kernel).into());
    let bias = network.bias(weights, name, width)?;
    let result = network.tensor(shape);
    let across = width.div_ceil(TILE);
    network.operation(Operation {
        label: name.into(),
        body: include_str!("shaders/surroundings.wgsl"),
        constants: vec![
            ("WIDTH", number(width)),
            ("PART", number(inputs)),
            ("KERNEL", number(kernel)),
            ("BEFORE", number(kernel / 2)),
            ("ACROSS", number(across)),
        ],
        helpers: Activation::Gelu.wgsl(),
        bindings: vec![
            Binding::reads("source", Element::Float4, rows),
            Binding::constant("weight", Element::Halves8, weight),
            Binding::constant("bias", Element::Float, bias),
            Binding::writes("result", result),
        ],
        groups: across * ROWS.div_ceil(TILE),
    });
    Ok(result)
}
