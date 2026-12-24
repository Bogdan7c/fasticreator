//! Две сети. Какая из них в файле и во сколько раз она увеличивает, видно по самим весам.
//!
//! - **Compact** (Real-ESRGAN): десятки одинаковых свёрток подряд, маленькая и быстрая.
//! - **RealPLKSR**: блоки с большим окном 17 × 17, вчетверо-вшестеро больше счёта.
use super::layers::After;
use crate::{
    error::Result,
    kernel::Kernel,
    network::{Network, NetworkBuilder, Shape, TensorId},
    picture::Grid,
    shelf::Model,
    weights::Weights,
};
use gpu::Gpu;
use std::sync::Arc;

/// Какой сетью работать. Веса лежат прямо в программе, лицензии — рядом с ними.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DetailNetwork {
    /// Учёна увеличивать вдвое, самая лёгкая.
    Small,
    /// Учёна увеличивать вчетверо.
    Fast,
    /// Вчетверо, самая правдивая и раз в семь дороже.
    Best,
    #[cfg(test)]
    Given(&'static [u8]),
}

impl DetailNetwork {
    fn weights(self) -> &'static [u8] {
        match self {
            Self::Small => include_bytes!("../../models/detail/small.safetensors"),
            Self::Fast => include_bytes!("../../models/detail/fast.safetensors"),
            Self::Best => include_bytes!("../../models/detail/best.safetensors"),
            #[cfg(test)]
            Self::Given(weights) => weights,
        }
    }
}

/// Как лежит ответ сети.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// В каждой старой точке все новые: для каждого цвета подряд, строка за строкой.
    Packed,
    /// Обычная картинка нового размера.
    Large,
}

/// Сеть, собранная под плитку одного размера.
pub struct DetailModel {
    pub(super) network: Arc<Network>,
    /// Красный, зелёный и синий от нуля до единицы и пустое.
    pub(super) picture: TensorId,
    pub(super) answer: TensorId,
    pub(super) layout: Layout,
    /// Во сколько раз больше становится картинка.
    pub(super) scale: u32,
}

impl DetailModel {
    pub(super) fn build(gpu: &Gpu, weights: &Weights<'_>, grid: Grid) -> Result<Self> {
        let mut network = NetworkBuilder::new("detail", 1);
        let picture = network.tensor(Shape {
            places: grid.places(),
            channels: 4,
        });
        let (answer, layout, scale) = if weights.has("body.0.weight") {
            compact(&mut network, weights, (picture, grid))?
        } else {
            plksr(&mut network, weights, (picture, grid))?
        };
        network.answer(answer);
        Ok(Self {
            network: Arc::new(network.finish(gpu)?),
            picture,
            answer,
            layout,
            scale,
        })
    }
}

impl Model for DetailModel {
    /// Какая сеть и стороны плитки.
    type Key = (DetailNetwork, [u32; 2]);

    fn load(gpu: &Gpu, (network, [width, height]): &Self::Key) -> Result<Self> {
        let grid = Grid {
            width: *width,
            height: *height,
        };
        Self::build(gpu, &Weights::read(network.weights())?, grid)
    }

    fn bytes(&self) -> u64 {
        self.network.bytes()
    }

    fn is_held(&self) -> bool {
        Arc::strong_count(&self.network) > 1
    }
}

/// Во сколько раз увеличивает сеть, у которой в последнем слое столько выходов: по три цвета на новую точку.
fn scale_of(network: &NetworkBuilder<'_>, ending: &Kernel) -> Result<u32> {
    let points = ending.outputs / 3;
    let scale = points.isqrt();
    if scale * scale * 3 == ending.outputs && scale > 0 {
        Ok(scale)
    } else {
        Err(network.error(format!("в последнем слое {} выходов", ending.outputs)))
    }
}

fn compact(
    network: &mut NetworkBuilder<'_>,
    weights: &Weights<'_>,
    (picture, grid): (TensorId, Grid),
) -> Result<(TensorId, Layout, u32)> {
    let mut seen = picture;
    let mut layer = 0;
    // За каждой свёрткой, кроме последней, стоят доли отрицательных чисел.
    loop {
        let name = format!("body.{layer}");
        let kernel = Kernel::window(weights, &name)?;
        let slopes = format!("body.{}.weight", layer + 1);
        if !weights.has(&slopes) {
            let scale = scale_of(network, &kernel)?;
            let points = scale * scale;
            let after = After::Frame { picture, points };
            let answer = network.window(&name, &kernel, (seen, grid), after)?;
            return Ok((answer, Layout::Packed, scale));
        }
        let (_, slopes) = weights.floats::<1>(&slopes)?;
        network.new_portion();
        seen = network.window(&name, &kernel, (seen, grid), After::Slopes(&slopes))?;
        layer += 2;
    }
}

fn plksr(
    network: &mut NetworkBuilder<'_>,
    weights: &Weights<'_>,
    (picture, grid): (TensorId, Grid),
) -> Result<(TensorId, Layout, u32)> {
    let first = Kernel::window(weights, "feats.0")?;
    let mut seen = network.window("feats.0", &first, (picture, grid), After::AsIs)?;
    let mut block = 1;
    while weights.has(&format!("feats.{block}.norm.weight")) {
        seen = plksr_block(network, weights, &format!("feats.{block}"), (seen, grid))?;
        block += 1;
    }
    // Между блоками и последним слоем при обучении стоял ещё один, без весов.
    let name = format!("feats.{}", block + 1);
    let ending = Kernel::window(weights, &name)?;
    let scale = scale_of(network, &ending)?;
    let points = scale * scale;
    let after = After::Frame { picture, points };
    let packed = network.window(&name, &ending, (seen, grid), after)?;
    if !weights.has("to_img.offset.weight") {
        return Ok((packed, Layout::Packed, scale));
    }
    let offset = Kernel::window(weights, "to_img.offset")?;
    let scope = Kernel::window(weights, "to_img.scope")?;
    let moved = network.window("to_img.offset", &offset, (packed, grid), After::AsIs)?;
    let shared = After::ShareOf(moved);
    let moved = network.window("to_img.scope", &scope, (packed, grid), shared)?;
    let ending = Kernel::window(weights, "to_img.end_conv")?;
    let answer = network.regrow("to_img", (packed, grid), moved, &ending, scale)?;
    Ok((answer, Layout::Large, scale))
}

fn plksr_block(
    network: &mut NetworkBuilder<'_>,
    weights: &Weights<'_>,
    name: &str,
    (input, grid): (TensorId, Grid),
) -> Result<TensorId> {
    let steps = [
        ("channel_mixer.0", After::Mish),
        ("channel_mixer.2", After::AsIs),
        ("lk.conv", After::KeepRest),
    ];
    let mut seen = input;
    for (part, after) in steps {
        let label = format!("{name}.{part}");
        // Свёртки тяжёлые: каждая уходит своей записью, чтобы срочная работа могла вклиниться.
        network.new_portion();
        seen = network.window(
            &label,
            &Kernel::window(weights, &label)?,
            (seen, grid),
            after,
        )?;
    }
    network.new_portion();
    let label = format!("{name}.attn.f.0");
    let kernel = Kernel::window(weights, &label)?;
    seen = network.window(&label, &kernel, (seen, grid), After::ShareOf(seen))?;
    let label = format!("{name}.refine");
    let kernel = Kernel::window(weights, &label)?;
    seen = network.window(&label, &kernel, (seen, grid), After::AsIs)?;
    let label = format!("{name}.norm");
    let (_, scale) = weights.floats::<1>(&format!("{label}.weight"))?;
    let (_, shift) = weights.floats::<1>(&format!("{label}.bias"))?;
    network.even_parts(&label, seen, [&scale, &shift], input)
}
