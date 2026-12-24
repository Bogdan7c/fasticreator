//! Сеть: картинка пять раз уменьшается вдвое, три последних размера складываются от мелкого к подробному, и каждый
//! отвечает за лица своей величины.
use crate::{
    error::Result,
    kernel::Kernel,
    layers::{Activation, number},
    network::{Binding, Element, Network, NetworkBuilder, Operation, Shape, TensorId},
    picture::{Grid, Pace},
    shelf::Model,
    weights::Weights,
};
use gpu::Gpu;
use std::sync::Arc;

/// Каналы ответа: лицо ли это, уверенность, рамка и пять точек.
pub(super) const ANSWER: u32 = 16;
/// Сколько точек кадра в одной клетке каждого уровня.
pub(super) const STRIDES: [u32; 3] = [8, 16, 32];
/// Стороны входа кратны самой крупной клетке, иначе уровни не сложатся.
pub(super) const MULTIPLE: u32 = STRIDES[2];

pub(super) struct FaceModel {
    pub(super) network: Arc<Network>,
    /// Красный, зелёный и синий от нуля до 255 и пустое.
    pub(super) picture: TensorId,
    /// Ответ каждого уровня, клетка за клеткой.
    pub(super) answers: [TensorId; 3],
}

impl FaceModel {
    pub(super) fn build(gpu: &Gpu, weights: &Weights<'_>, grid: Grid) -> Result<Self> {
        let mut network = NetworkBuilder::new("faces", 1);
        let picture = network.tensor(Shape {
            places: grid.places(),
            channels: 4,
        });
        let kernel = Kernel::window(weights, "stem")?;
        let relu = Activation::Relu;
        let seen = network.picture_conv("stem", &kernel, (picture, grid), Pace::Second, relu)?;
        let mut rows = (seen, grid.halved());
        let mut levels = Vec::new();
        for stage in 0..6 {
            // Между первыми двумя ступенями и перед третьей картинка размера не меняет.
            if !matches!(stage, 0 | 2) {
                rows = network.greatest(&format!("stage.{stage}.greatest"), rows)?;
            }
            for unit in (0..).map(|unit| format!("stage.{stage}.{unit}")) {
                if !weights.has(&format!("{unit}.point.weight")) {
                    break;
                }
                rows.0 = link(&mut network, weights, &unit, rows, relu)?;
            }
            if stage >= 3 {
                levels.push(rows);
            }
        }
        let [fine, middle, coarse] = levels[..] else {
            return Err(network.error("уровней не три"));
        };
        let mut join =
            |level: usize, (own, grid): (TensorId, Grid), above: Option<_>| -> Result<_> {
                let sum = match above {
                    None => own,
                    Some(above) => {
                        let label = format!("neck.{level}.join");
                        network.double(&label, above, own, Activation::Keep)?
                    }
                };
                let seen = link(
                    &mut network,
                    weights,
                    &format!("neck.{level}"),
                    (sum, grid),
                    relu,
                )?;
                Ok((seen, grid))
            };
        let coarse = join(2, coarse, None)?;
        let middle = join(1, middle, Some(coarse))?;
        let fine = join(0, fine, Some(middle))?;
        let mut answers = [fine.0; 3];
        for (level, rows) in [fine, middle, coarse].into_iter().enumerate() {
            let name = format!("head.{level}");
            let answer = link(&mut network, weights, &name, rows, Activation::Keep)?;
            if network.shape(answer).channels != ANSWER {
                return Err(network.error(format!("{name}: каналов не {ANSWER}")));
            }
            network.answer(answer);
            answers[level] = answer;
        }
        Ok(Self {
            network: Arc::new(network.finish(gpu)?),
            picture,
            answers,
        })
    }
}

/// Звено: точка перемешивает свои каналы, потом каждый канал смотрит на соседей.
fn link(
    network: &mut NetworkBuilder<'_>,
    weights: &Weights<'_>,
    name: &str,
    rows: (TensorId, Grid),
    after: Activation,
) -> Result<TensorId> {
    let part = format!("{name}.point");
    let kernel = Kernel::window(weights, &part)?;
    let mixed = network.dense_kernel(&part, &kernel, rows.0, Activation::Keep)?;
    let part = format!("{name}.near");
    let kernel = Kernel::window(weights, &part)?;
    network.picture_conv(&part, &kernel, (mixed, rows.1), Pace::Every, after)
}

impl NetworkBuilder<'_> {
    /// Картинка вдвое меньше: от каждых четырёх точек остаётся наибольшее число канала.
    fn greatest(
        &mut self,
        label: &str,
        (input, grid): (TensorId, Grid),
    ) -> Result<(TensorId, Grid)> {
        const GROUP: u32 = 64;
        let shape = self.shape(input);
        let fits = shape.places == grid.places()
            && grid.width.is_multiple_of(2)
            && grid.height.is_multiple_of(2)
            && shape.channels.is_multiple_of(4);
        if !fits {
            return Err(self.error(format!("{label}: картинка {shape:?} на {grid:?}")));
        }
        let small = grid.halved();
        let output = self.tensor(Shape {
            places: small.places(),
            channels: shape.channels,
        });
        let count = small.places() * shape.channels / 4;
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/greatest.wgsl"),
            constants: vec![
                ("WIDTH", number(small.width)),
                ("CHANNELS", number(shape.channels / 4)),
                ("COUNT", number(count)),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(GROUP),
        });
        Ok((output, small))
    }
}

impl Model for FaceModel {
    /// Стороны входа.
    type Key = [u32; 2];

    fn load(gpu: &Gpu, [width, height]: &Self::Key) -> Result<Self> {
        let weights = include_bytes!("../../models/faces/weights.safetensors");
        let grid = Grid {
            width: *width,
            height: *height,
        };
        Self::build(gpu, &Weights::read(weights)?, grid)
    }

    fn bytes(&self) -> u64 {
        self.network.bytes()
    }

    fn is_held(&self) -> bool {
        Arc::strong_count(&self.network) > 1
    }
}
