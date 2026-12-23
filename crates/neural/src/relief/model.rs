//! Вся модель под один размер кадра.
use super::{FILES, mould::mould, see::see};
use crate::{
    error::Result,
    network::{Network, NetworkBuilder, Shape, TensorId},
    picture::Grid,
    shelf::Model,
    weights::{Weights, open_files},
};
use gpu::Gpu;
use std::{path::PathBuf, sync::Arc};

/// Сторона плитки в точках.
pub(super) const TILE: u32 = 14;

/// На сколько плиток поделён кадр.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tiles {
    pub(super) across: u32,
    pub(super) down: u32,
}

impl Tiles {
    /// Больше плиток — точнее края, но дольше счёт. Сеть учили на числе от 1200 до 3600.
    const COUNT: f64 = 3600.0;

    /// Плитки почти квадратные, поэтому их число по сторонам зависит от формы кадра.
    pub fn for_picture(size: gpu::Size) -> Self {
        Self::about(Self::COUNT, f64::from(size.width) / f64::from(size.height))
    }

    pub(super) fn about(count: f64, aspect: f64) -> Self {
        /// Уже этого кадры не бывают осмысленными, а сеть перестала бы помещаться в память.
        const LONGEST: f64 = 240.0;
        let side = |tiles: f64| tiles.sqrt().round().clamp(1.0, LONGEST) as u32;
        Self {
            across: side(count * aspect),
            down: side(count / aspect),
        }
    }

    pub(super) const fn grid(self) -> Grid {
        Grid {
            width: self.across,
            height: self.down,
        }
    }

    /// Размер кадра на входе сети.
    pub(super) const fn picture(self) -> Grid {
        Grid {
            width: self.across * TILE,
            height: self.down * TILE,
        }
    }
}

/// Модель, которая видит рельеф.
pub struct ReliefModel {
    pub(super) network: Arc<Network>,
    /// Точки кадра: красный, зелёный, синий и пустой канал.
    pub(super) picture: TensorId,
    pub(super) answer: TensorId,
    /// Точек в ответе по сторонам.
    pub(super) grid: Grid,
}

impl ReliefModel {
    pub(super) fn build(gpu: &Gpu, weights: &[u8], tiles: Tiles) -> Result<Self> {
        let weights = Weights::read(weights)?;
        let mut network = NetworkBuilder::new("relief", 1);
        let picture = network.tensor(Shape {
            places: tiles.picture().places(),
            channels: 4,
        });
        let seen = see(&mut network, &weights, picture, tiles)?;
        let (answer, grid) = mould(&mut network, &weights, seen, tiles.grid())?;
        Ok(Self {
            network: Arc::new(network.finish(gpu)?),
            picture,
            answer,
            grid,
        })
    }
}

impl Model for ReliefModel {
    /// Папка с файлами модели и форма кадра: сеть собирается под неё.
    type Key = (PathBuf, Tiles);

    fn load(gpu: &Gpu, (folder, tiles): &Self::Key) -> Result<Self> {
        let [weights] = open_files(folder, FILES)?;
        Self::build(gpu, &weights, *tiles)
    }

    fn bytes(&self) -> u64 {
        self.network.bytes()
    }

    fn is_held(&self) -> bool {
        Arc::strong_count(&self.network) > 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_follow_the_shape_of_the_picture() {
        let tiles = |width, height| {
            let Tiles { across, down } = Tiles::for_picture(gpu::Size { width, height });
            [across, down]
        };
        assert_eq!(tiles(3840, 2160), [80, 45]);
        assert_eq!(tiles(1080, 1920), [45, 80]);
        assert_eq!(tiles(1000, 1000), [60, 60]);
        assert_eq!(tiles(100_000, 2), [240, 1]);
    }
}
