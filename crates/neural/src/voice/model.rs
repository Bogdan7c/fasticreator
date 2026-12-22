//! Строение сети DeepFilterNet3. Имена слоёв совпадают с именами весов из `convert.py`.
use super::signal::{self, BINS, DEEP_BINS, HOP, TAPS, Tables};
use crate::{
    error::Result,
    layers::{Activation, Stride},
    network::{Network, NetworkBuilder, Shape, TensorId},
    shelf::Model,
    weights::Weights,
};
use gpu::Gpu;
use std::sync::Arc;

/// Рядов за один прогон: 1,28 секунды звука.
const STEPS: u32 = 128;

static WEIGHTS: &[u8] = include_bytes!("../../models/voice/weights.safetensors");

/// Модель очистки голоса.
pub struct VoiceCleaner {
    network: Arc<Network>,
    noisy: TensorId,
    clean: TensorId,
}

impl VoiceCleaner {
    pub(super) fn network(&self) -> &Arc<Network> {
        &self.network
    }

    /// Вход: ряды по 480 отсчётов.
    pub(super) fn noisy(&self) -> TensorId {
        self.noisy
    }

    /// Выход той же длины, но с задержкой [`signal::DELAY`].
    pub(super) fn clean(&self) -> TensorId {
        self.clean
    }

    pub(super) fn samples_per_run(&self) -> usize {
        self.network.steps() as usize * HOP
    }
}

impl Model for VoiceCleaner {
    type Key = ();

    fn load(gpu: &Gpu, (): &()) -> Result<Self> {
        let weights = Weights::read(WEIGHTS)?;
        let mut network = NetworkBuilder::new("voice", STEPS);
        let tables = Tables::new(&mut network);
        let noisy = network.tensor(Shape::flat(HOP as u32));
        let spectrum = signal::analyse(&mut network, tables, noisy);
        let encoded = encode(&mut network, &weights, spectrum)?;
        let mask = decode_bands(&mut network, &weights, &encoded)?;
        let taps = decode_deep(&mut network, &weights, &encoded)?;
        let enhanced = signal::enhance(&mut network, spectrum, mask, taps);
        debug_assert_eq!(network.shape(enhanced).places, BINS);
        let clean = signal::synthesise(&mut network, tables, enhanced);
        Ok(Self {
            network: Arc::new(network.finish(gpu)?),
            noisy,
            clean,
        })
    }

    fn bytes(&self) -> u64 {
        self.network.bytes()
    }

    fn is_held(&self) -> bool {
        Arc::strong_count(&self.network) > 1
    }
}

/// Всё, что обе половины ответа берут у общей части сети.
struct Encoded {
    /// Полосы слуха, от подробного к общему.
    bands: [TensorId; 4],
    deep: TensorId,
    /// Общее впечатление о ряде: 512 чисел.
    summary: TensorId,
}

/// Свёртка по местам, а за ней смешивание каналов: так сеть устроена почти везде.
fn block<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    name: &str,
    input: TensorId,
    stride: Stride,
) -> Result<TensorId> {
    let depth = network.conv(
        weights,
        &format!("{name}.depth"),
        input,
        stride,
        Activation::Keep,
    )?;
    network.linear(weights, &format!("{name}.point"), depth, Activation::Relu)
}

fn encode<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    spectrum: TensorId,
) -> Result<Encoded> {
    let levels = signal::band_levels(network, spectrum);
    let erb0 = network.conv(weights, "enc.erb0", levels, Stride::Same, Activation::Relu)?;
    let erb1 = block(network, weights, "enc.erb1", erb0, Stride::Halve)?;
    let erb2 = block(network, weights, "enc.erb2", erb1, Stride::Halve)?;
    let erb3 = block(network, weights, "enc.erb3", erb2, Stride::Same)?;

    let bins = signal::deep_bins(network, spectrum);
    let deep0 = block(network, weights, "enc.deep0", bins, Stride::Same)?;
    let deep1 = block(network, weights, "enc.deep1", deep0, Stride::Halve)?;
    let deep1 = network.flatten(deep1);
    let embedded = network.linear(weights, "enc.deep_embed", deep1, Activation::Relu)?;

    let erb3_flat = network.flatten(erb3);
    let together = network.add("enc.together", erb3_flat, embedded)?;
    let entry = network.linear(weights, "enc.gru_in", together, Activation::Relu)?;
    let memory = network.gru(weights, "enc.gru", entry)?;
    let summary = network.linear(weights, "enc.gru_out", memory, Activation::Relu)?;
    Ok(Encoded {
        bands: [erb0, erb1, erb2, erb3],
        deep: deep0,
        summary,
    })
}

/// Громкость каждой полосы слуха, от нуля до единицы.
fn decode_bands<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    encoded: &Encoded,
) -> Result<TensorId> {
    let entry = network.linear(weights, "erb_dec.gru_in", encoded.summary, Activation::Relu)?;
    let first = network.gru(weights, "erb_dec.gru1", entry)?;
    let second = network.gru(weights, "erb_dec.gru2", first)?;
    let summary = network.linear(weights, "erb_dec.gru_out", second, Activation::Relu)?;
    let [erb0, erb1, erb2, erb3] = encoded.bands;
    // От общего к подробному, на каждом шаге подмешивая то, что видел вход.
    let mut picture = network.reshape(summary, network.shape(erb3))?;
    for (level, seen, stride) in [
        (3, erb3, Stride::Same),
        (2, erb2, Stride::Double),
        (1, erb1, Stride::Double),
    ] {
        let mixed = skip(network, weights, level, seen, picture)?;
        picture = block(
            network,
            weights,
            &format!("erb_dec.up{level}"),
            mixed,
            stride,
        )?;
    }
    let mixed = skip(network, weights, 0, erb0, picture)?;
    network.conv(
        weights,
        "erb_dec.mask",
        mixed,
        Stride::Same,
        Activation::Sigmoid,
    )
}

/// Подмешивает к картине то, что вход видел на этой же подробности.
fn skip<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    level: u32,
    seen: TensorId,
    picture: TensorId,
) -> Result<TensorId> {
    let name = format!("erb_dec.skip{level}");
    let path = network.conv(weights, &name, seen, Stride::Same, Activation::Relu)?;
    network.add(&format!("{name}.add"), path, picture)
}

/// Для каждой нижней частоты — множители к пяти соседним рядам.
fn decode_deep<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    encoded: &Encoded,
) -> Result<TensorId> {
    let entry = network.linear(weights, "df_dec.gru_in", encoded.summary, Activation::Relu)?;
    let first = network.gru(weights, "df_dec.gru1", entry)?;
    let second = network.gru(weights, "df_dec.gru2", first)?;
    let around = network.linear(weights, "df_dec.skip", encoded.summary, Activation::Keep)?;
    let memory = network.add("df_dec.memory", second, around)?;
    let answer = network.linear(weights, "df_dec.coefficients", memory, Activation::Tanh)?;
    let time = network.conv(
        weights,
        "df_dec.path.time",
        encoded.deep,
        Stride::Same,
        Activation::Keep,
    )?;
    let path = network.conv(
        weights,
        "df_dec.path.point",
        time,
        Stride::Same,
        Activation::Relu,
    )?;
    let taps = network.reshape(
        answer,
        Shape {
            places: DEEP_BINS,
            channels: TAPS * 2,
        },
    )?;
    network.add("df_dec.taps", taps, path)
}
