//! Строение Whisper (OpenAI, MIT). Имена весов — как в файлах Hugging Face.
//!
//! Кодировщик слушает 30 секунд целиком. Декодер пишет текст по одному слогу, сразу для
//! нескольких кусков звука: веса при этом читаются из памяти один раз на всех.
use super::{FILES, ROWS, spectrum, vocabulary::Vocabulary};
use crate::{
    error::{NeuralError, Result},
    layers::{Activation, number},
    network::{
        Beginning, Binding, Element, Network, NetworkBuilder, Operation, Shape, StateId, TensorId,
    },
    shelf::Model,
    transformer::{Attention, HEAD, Known, Memory},
    weights::Weights,
};
use gpu::Gpu;
use memmap2::Mmap;
use std::{fs::File, path::PathBuf, sync::Arc};

/// Больше слогов в одном куске Whisper не пишет.
pub(super) const TOKENS: u32 = 448;
/// Сколько кусков звука декодер ведёт одновременно.
pub(super) const LANES: u32 = 4;

/// Размеры модели, прочитанные из самих весов.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sizes {
    pub(super) bands: u32,
    pub(super) width: u32,
    pub(super) encoder_layers: u32,
    pub(super) decoder_layers: u32,
    pub(super) vocabulary: u32,
}

impl Sizes {
    fn read(weights: &Weights<'_>) -> Result<Self> {
        let count = |part: &str| {
            let name = |layer: u32| format!("model.{part}.layers.{layer}.fc1.weight");
            (0..).take_while(|layer| weights.has(&name(*layer))).count() as u32
        };
        let side = |name: &str, axis: usize| -> Result<u32> {
            let shape = weights.shape(name)?;
            let side = shape
                .get(axis)
                .and_then(|side| u32::try_from(*side).ok())
                .filter(|side| *side > 0);
            side.ok_or_else(|| NeuralError::Weights(format!("{name}: размеры {shape:?}")))
        };
        let sizes = Self {
            bands: side("model.encoder.conv1.weight", 1)?,
            width: side("model.encoder.conv1.weight", 0)?,
            encoder_layers: count("encoder"),
            decoder_layers: count("decoder"),
            vocabulary: side("model.decoder.embed_tokens.weight", 0)?,
        };
        let rows = side("model.encoder.embed_positions.weight", 0)?;
        let tokens = side("model.decoder.embed_positions.weight", 0)?;
        if rows != ROWS || tokens != TOKENS || sizes.encoder_layers * sizes.decoder_layers == 0 {
            return Err(NeuralError::Weights(format!(
                "это не Whisper: {sizes:?}, рядов {rows}, слогов {tokens}"
            )));
        }
        Ok(sizes)
    }
}

/// Кодировщик: звук превращается в то, что декодер будет переспрашивать.
pub(super) struct Encoder {
    pub(super) network: Arc<Network>,
    /// 30 секунд звука.
    pub(super) sound: TensorId,
    /// Ключи и значения для слоя декодера; следующая порция ложится на то же место.
    pub(super) heard: [StateId; 2],
    /// Порции, после которых готов очередной слой, начинаются с этой.
    pub(super) first_answer: usize,
}

/// Декодер.
pub(super) struct Decoder {
    pub(super) network: Arc<Network>,
    /// Последний написанный слог каждой дорожки.
    pub(super) tokens: TensorId,
    /// Каким по счёту он стоит.
    pub(super) places: TensorId,
    /// Насколько вероятен каждый следующий слог.
    pub(super) scores: TensorId,
    /// Что услышал кодировщик: ключи и значения каждого слоя, дорожки подряд.
    pub(super) heard: Vec<[StateId; 2]>,
}

/// Модель распознавания речи.
pub struct SpeechModel {
    pub(super) vocabulary: Vocabulary,
    pub(super) sizes: Sizes,
    pub(super) encoder: Encoder,
    pub(super) decoder: Decoder,
}

impl SpeechModel {
    /// Веса, словарь и правила — содержимое [`FILES`].
    pub(super) fn build(gpu: &Gpu, [weights, words, rules]: [&[u8]; 3]) -> Result<Self> {
        let weights = Weights::read(weights)?;
        let sizes = Sizes::read(&weights)?;
        Ok(Self {
            vocabulary: Vocabulary::read(words, rules, sizes.vocabulary)?,
            sizes,
            encoder: encoder(gpu, &weights, sizes)?,
            decoder: decoder(gpu, &weights, sizes)?,
        })
    }
}

impl Model for SpeechModel {
    /// Папка с файлами модели.
    type Key = PathBuf;

    fn load(gpu: &Gpu, folder: &PathBuf) -> Result<Self> {
        let open = |name: &str| {
            let path = folder.join(name);
            // SAFETY: файлы модели после скачивания не меняются: новая версия кладётся в другую
            // папку. Отображение живёт только до конца загрузки.
            let bytes = File::open(&path).and_then(|file| unsafe { Mmap::map(&file) });
            bytes.map_err(|error| NeuralError::Weights(format!("{}: {error}", path.display())))
        };
        let [weights, words, rules] = FILES.map(open);
        let (weights, words, rules) = (weights?, words?, rules?);
        Self::build(gpu, [&weights, &words, &rules])
    }

    fn bytes(&self) -> u64 {
        self.encoder.network.bytes() + self.decoder.network.bytes()
    }

    fn is_held(&self) -> bool {
        Arc::strong_count(&self.encoder.network) > 1 || Arc::strong_count(&self.decoder.network) > 1
    }
}

fn encoder(gpu: &Gpu, weights: &Weights<'_>, sizes: Sizes) -> Result<Encoder> {
    let mut network = NetworkBuilder::new("speech.encoder", ROWS);
    let network = &mut network;
    let sound = network.tensor(Shape::flat(super::WINDOW_SAMPLES / ROWS));
    let spectrum = spectrum::hear(network, sound, sizes.bands);
    let first = moments(network, weights, "model.encoder.conv1", spectrum, 1)?;
    let second = moments(network, weights, "model.encoder.conv2", first, 2)?;
    let mut rows = place(network, weights, second)?;
    for layer in 0..sizes.encoder_layers {
        network.new_portion();
        let name = format!("model.encoder.layers.{layer}");
        let calm = network.layer_norm(weights, &format!("{name}.self_attn_layer_norm"), rows)?;
        let from = ask(network, weights, &format!("{name}.self_attn"), calm)?;
        let answer = network.attend_all(&format!("{name}.self_attn"), from)?;
        rows = join(network, weights, &format!("{name}.self_attn"), rows, answer)?;
        rows = think(network, weights, &name, rows)?;
    }
    let heard = network.layer_norm(weights, "model.encoder.layer_norm", rows)?;
    let bytes = u64::from(ROWS * sizes.width) * 2;
    let kept = [(); 2].map(|()| network.state(Beginning::Anything(bytes)));
    let first_answer = sizes.encoder_layers as usize + 1;
    for layer in 0..sizes.decoder_layers {
        network.new_portion();
        for (state, part) in kept.into_iter().zip(["k_proj", "v_proj"]) {
            let name = format!("model.decoder.layers.{layer}.encoder_attn.{part}");
            let rows = network.dense(weights, &name, heard, Activation::Keep)?;
            network.keep(&name, rows, state, "row", None)?;
        }
    }
    Ok(Encoder {
        network: Arc::new(std::mem::replace(network, NetworkBuilder::new("", 1)).finish(gpu)?),
        sound,
        heard: kept,
        first_answer,
    })
}

fn decoder(gpu: &Gpu, weights: &Weights<'_>, sizes: Sizes) -> Result<Decoder> {
    let mut network = NetworkBuilder::new("speech.decoder", LANES);
    let (tokens, places) = (
        network.tensor(Shape::flat(1)),
        network.tensor(Shape::flat(1)),
    );
    let words = weights.get("model.decoder.embed_tokens.weight")?;
    let words = (network.constant(words.1), words.0);
    let spots: ([u32; 2], _) = weights.get("model.decoder.embed_positions.weight")?;
    let spots = network.constant(spots.1);
    let mut rows = network.tensor(Shape::flat(sizes.width));
    network.operation(Operation {
        label: "speech.embed".into(),
        body: include_str!("shaders/embed.wgsl"),
        constants: vec![("WIDTH", number(sizes.width))],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("tokens", Element::Float, tokens),
            Binding::reads("places", Element::Float, places),
            Binding::constant("words", Element::Halves8, words.0),
            Binding::constant("spots", Element::Halves8, spots),
            Binding::writes("result", rows),
        ],
        groups: (LANES * sizes.width / 8).div_ceil(64),
    });
    let memory = |network: &mut NetworkBuilder<'_>, rows: u32| {
        let bytes = u64::from(LANES * rows * sizes.width) * 2;
        [(); 2].map(|()| network.state(Beginning::Anything(bytes)))
    };
    let mut heard = Vec::new();
    for layer in 0..sizes.decoder_layers {
        let name = format!("model.decoder.layers.{layer}");
        // Что уже написано.
        let written = memory(&mut network, TOKENS);
        let part = format!("{name}.self_attn");
        let calm = network.layer_norm(weights, &format!("{part}_layer_norm"), rows)?;
        let from = ask(&mut network, weights, &part, calm)?;
        for (rows, state) in [(from.keys, written[0]), (from.values, written[1])] {
            let place = format!("row * {TOKENS}u + u32(at[at_start + row])");
            network.keep(&part, rows, state, &place, Some(places))?;
        }
        let [keys, values] = written;
        let known = Memory {
            keys,
            values,
            rows: TOKENS,
        };
        let answer = network.attend_kept(&part, from.queries, known, Known::UpTo(places))?;
        rows = join(&mut network, weights, &part, rows, answer)?;
        // Что услышано.
        let [keys, values] = memory(&mut network, ROWS);
        heard.push([keys, values]);
        let part = format!("{name}.encoder_attn");
        let calm = network.layer_norm(weights, &format!("{part}_layer_norm"), rows)?;
        let queries = network.dense(weights, &format!("{part}.q_proj"), calm, Activation::Keep)?;
        let known = Memory {
            keys,
            values,
            rows: ROWS,
        };
        let answer = network.attend_kept(&part, queries, known, Known::Everything)?;
        rows = join(&mut network, weights, &part, rows, answer)?;
        rows = think(&mut network, weights, &name, rows)?;
    }
    let calm = network.layer_norm(weights, "model.decoder.layer_norm", rows)?;
    let nothing = network.table(&vec![0f32; sizes.vocabulary as usize]);
    // Ответ сравнивается с той же таблицей слогов, из которой берутся входы.
    let scores = network.dense_by("speech.scores", calm, words, nothing, Activation::Keep)?;
    Ok(Decoder {
        network: Arc::new(network.finish(gpu)?),
        tokens,
        places,
        scores,
        heard,
    })
}

/// Запрос, ключ и значение одного слоя внимания.
fn ask<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    rows: TensorId,
) -> Result<Attention> {
    let mut part =
        |part: &str| network.dense(weights, &format!("{name}.{part}"), rows, Activation::Keep);
    Ok(Attention {
        queries: part("q_proj")?,
        keys: part("k_proj")?,
        values: part("v_proj")?,
    })
}

/// Смешивает головы и добавляет ответ внимания к рядам.
fn join<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    rows: TensorId,
    answer: TensorId,
) -> Result<TensorId> {
    let mixed = network.dense(
        weights,
        &format!("{name}.out_proj"),
        answer,
        Activation::Keep,
    )?;
    network.add(&format!("{name}.join"), rows, mixed)
}

/// Два полносвязных слоя в конце каждого слоя трансформера.
fn think<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    rows: TensorId,
) -> Result<TensorId> {
    let calm = network.layer_norm(weights, &format!("{name}.final_layer_norm"), rows)?;
    let wide = network.dense(weights, &format!("{name}.fc1"), calm, Activation::Gelu)?;
    let narrow = network.dense(weights, &format!("{name}.fc2"), wide, Activation::Keep)?;
    network.add(&format!("{name}.join"), rows, narrow)
}

/// Свёртка по трём соседним моментам. Шаг 2 вдвое сокращает их число.
fn moments<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    source: TensorId,
    stride: u32,
) -> Result<TensorId> {
    let Shape { places, channels } = network.shape(source);
    let ([outputs, inputs, near], halves) = weights.get(&format!("{name}.weight"))?;
    if inputs != channels || near != 3 {
        return Err(NeuralError::Weights(format!(
            "{name}: входов {inputs}, моментов {near}"
        )));
    }
    let wide = network.tensor(Shape {
        places: places / stride,
        channels: channels * 3,
    });
    network.operation(Operation {
        label: format!("{name}.neighbours"),
        body: include_str!("shaders/neighbours.wgsl"),
        constants: vec![
            ("MOMENTS", number(ROWS * places)),
            ("CHANNELS", number(channels)),
            ("STRIDE", number(stride)),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("source", Element::Float4, source),
            Binding::writes("result", wide),
        ],
        groups: (ROWS * places / stride * 3 * channels / 4).div_ceil(64),
    });
    // В файле у каждого входа подряд лежат три момента, а рядам нужны входы подряд.
    let (inputs, near) = (inputs as usize, near as usize);
    let turned: Vec<u8> = halves
        .chunks_exact(inputs * near * 2)
        .flat_map(|output| {
            (0..near).flat_map(move |moment| {
                (0..inputs).flat_map(move |input| {
                    let at = (input * near + moment) * 2;
                    [output[at], output[at + 1]]
                })
            })
        })
        .collect();
    let weight = network.constant(turned.into());
    let bias = network.bias(weights, name, outputs)?;
    let sizes = [outputs, channels * 3];
    network.dense_by(name, wide, (weight, sizes), bias, Activation::Gelu)
}

/// Добавляет к рядам таблицу их места во времени.
fn place<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    rows: TensorId,
) -> Result<TensorId> {
    debug_assert!(HEAD.is_multiple_of(8));
    let shape = network.shape(rows);
    let (_, halves): ([u32; 2], _) = weights.get("model.encoder.embed_positions.weight")?;
    let places = network.constant(halves);
    let result = network.tensor(shape);
    network.operation(Operation {
        label: "speech.place".into(),
        body: include_str!("shaders/place.wgsl"),
        constants: vec![("WIDTH", number(shape.width()))],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("source", Element::Float4, rows),
            Binding::constant("places", Element::Halves8, places),
            Binding::writes("result", result),
        ],
        groups: (ROWS * shape.width() / 8).div_ceil(64),
    });
    Ok(result)
}
