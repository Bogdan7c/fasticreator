//! Вся сеть. Пять блоков по очереди ищут, куда всё сдвинулось: первый смотрит на картинку, уменьшенную в 16 раз, и
//! ловит большие движения, последний — на полную и поправляет мелочи.
use super::layers::{Given, Rough, Scene, Unfold};
use crate::{
    error::Result,
    kernel::Kernel,
    layers::Activation,
    network::{Network, NetworkBuilder, Shape, TensorId},
    picture::{Grid, Pace},
    shelf::Model,
    weights::Weights,
};
use gpu::Gpu;
use std::sync::Arc;

static WEIGHTS: &[u8] = include_bytes!("../../models/between/weights.safetensors");

/// Во сколько раз каждый блок уменьшает картинку.
const SCALES: [u32; 5] = [16, 8, 4, 2, 1];
/// Слоёв с одинаковым размером внутри блока.
const RESIDUALS: u32 = 8;

/// Сеть, собранная под один размер картинки.
pub struct BetweenModel {
    pub(super) network: Arc<Network>,
    /// Два кадра: красный, зелёный и синий от нуля до единицы и пустое.
    pub(super) pictures: [TensorId; 2],
    /// Какая доля пути от первого кадра ко второму пройдена, четыре одинаковых числа.
    pub(super) moment: TensorId,
    /// Откуда точка приехала: в первом кадре вправо и вниз, во втором вправо и вниз, в точках картинки.
    pub(super) flow: TensorId,
    /// Восемь чисел на точку; пятое — насколько верить первому кадру, до сигмоиды.
    pub(super) trust: TensorId,
}

impl BetweenModel {
    pub(super) fn build(gpu: &Gpu, weights: &[u8], grid: Grid) -> Result<Self> {
        let weights = Weights::read(weights)?;
        let mut network = NetworkBuilder::new("between", 1);
        let picture = Shape {
            places: grid.places(),
            channels: 4,
        };
        let pictures = [network.tensor(picture), network.tensor(picture)];
        let moment = network.tensor(Shape::flat(4));
        let [first, second] = pictures;
        let scene = Scene {
            pictures,
            seen: [
                look(&mut network, &weights, "first", (first, grid))?,
                look(&mut network, &weights, "second", (second, grid))?,
            ],
            moment,
            grid,
        };
        let mut known: Option<Given> = None;
        for (number, scale) in SCALES.into_iter().enumerate() {
            network.new_portion();
            let is_last = number + 1 == SCALES.len();
            let rough = block(
                &mut network,
                &weights,
                number,
                &scene,
                known,
                scale,
                is_last,
            )?;
            let flow = network.refine(&format!("flow{number}"), grid, known, rough)?;
            known = Some(Given { flow, rough });
        }
        // Блоков всегда пять, поэтому ответ есть.
        let Given { flow, rough } = known.ok_or_else(|| network.error("нет блоков"))?;
        network.answer(rough.answer);
        Ok(Self {
            network: Arc::new(network.finish(gpu)?),
            pictures,
            moment,
            flow,
            trust: rough.answer,
        })
    }
}

/// Признаки одного кадра: четыре числа на точку, по ним блоки узнают одно и то же место в двух кадрах.
fn look(
    network: &mut NetworkBuilder<'_>,
    weights: &Weights<'_>,
    label: &str,
    (picture, grid): (TensorId, Grid),
) -> Result<TensorId> {
    let soft = Activation::LeakyRelu;
    let half = grid.halved();
    let mut seen = (picture, grid);
    for (number, pace) in [Pace::Second, Pace::Every, Pace::Every]
        .into_iter()
        .enumerate()
    {
        let kernel = Kernel::window(weights, &format!("encode.cnn{number}"))?;
        let name = format!("{label}.look{number}");
        seen = (
            network.picture_conv(&name, &kernel, seen, pace, soft)?,
            half,
        );
    }
    let unfold = Unfold::read(weights, "encode.cnn3", 1)?;
    network.unfold(&format!("{label}.look"), &unfold, seen)
}

/// Один блок: собрать всё известное в своём масштабе и подумать над ним.
fn block(
    network: &mut NetworkBuilder<'_>,
    weights: &Weights<'_>,
    number: usize,
    scene: &Scene,
    known: Option<Given>,
    scale: u32,
    is_last: bool,
) -> Result<Rough> {
    let soft = Activation::LeakyRelu;
    let name = |part: &str| format!("block{number}.{part}");
    let gathered = network.gather(&name("gather"), scene, known, scale)?;
    let small = scene.grid.shrunk(scale);
    let [narrow, wide] = [name("conv0.0.0"), name("conv0.1.0")];
    let narrow = Kernel::window(weights, &narrow)?;
    let wide = Kernel::window(weights, &wide)?;
    let half = small.halved();
    let quarter = half.halved();
    let seen = network.picture_conv(
        &name("narrow"),
        &narrow,
        (gathered, small),
        Pace::Second,
        soft,
    )?;
    let mut seen = network.picture_conv(&name("wide"), &wide, (seen, half), Pace::Second, soft)?;
    for layer in 0..RESIDUALS {
        let part = format!("convblock.{layer}");
        let mut kernel = Kernel::window(weights, &name(&format!("{part}.conv")))?;
        // Ответ слоя умножают на выученные числа и складывают со входом: всё это одна свёртка.
        let (_, stretch) = weights.floats::<4>(&name(&format!("{part}.beta")))?;
        kernel.stretch(&stretch);
        kernel.join_same()?;
        let given = (seen, quarter);
        seen = network.picture_conv(&name(&part), &kernel, given, Pace::Every, soft)?;
    }
    let mut unfold = Unfold::read(weights, &name("lastconv.0"), 2)?;
    if is_last {
        // Подсказку следующему блоку читать некому.
        unfold.keep(8);
    }
    Ok(Rough {
        answer: network.unfold(&name("answer"), &unfold, (seen, quarter))?,
        grid: small,
        scale,
    })
}

impl Model for BetweenModel {
    /// Размер картинки: под него собраны шейдеры.
    type Key = (u32, u32);

    fn load(gpu: &Gpu, &(width, height): &Self::Key) -> Result<Self> {
        Self::build(gpu, WEIGHTS, Grid { width, height })
    }

    fn bytes(&self) -> u64 {
        self.network.bytes()
    }

    fn is_held(&self) -> bool {
        Arc::strong_count(&self.network) > 1
    }
}
