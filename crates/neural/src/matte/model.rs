//! Вся модель.
use super::{FILES, draw::draw, see::see};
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
pub(super) const TILE: u32 = 16;

/// Модель, которая рисует мягкий край.
pub struct MatteModel {
    network: Arc<Network>,
    picture: TensorId,
    answer: TensorId,
    side: u32,
}

impl MatteModel {
    pub(super) fn build(gpu: &Gpu, weights: &[u8]) -> Result<Self> {
        let weights = Weights::read(weights)?;
        let mut network = NetworkBuilder::new("matte", 1);
        let tiles = super::see::tiles(&network, &weights)?;
        let side = tiles * TILE;
        let picture = network.tensor(Shape {
            places: Grid::square(side).places(),
            channels: 4,
        });
        let seen = see(&mut network, &weights, picture, tiles)?;
        let answer = draw(&mut network, &weights, seen, picture, Grid::square(tiles))?;
        Ok(Self {
            network: Arc::new(network.finish(gpu)?),
            picture,
            answer,
            side,
        })
    }
}

impl MatteModel {
    /// Сеть, которую запускает [`Session`](crate::Session).
    pub const fn network(&self) -> &Arc<Network> {
        &self.network
    }

    /// Куда класть кусок кадра: красный, зелёный и синий от −1 до 1 и подсказка. Подсказка — 0 у фона, 1 у
    /// предмета и ½ там, где разбираться сети.
    pub const fn picture(&self) -> TensorId {
        self.picture
    }

    /// Откуда брать ответ: доля предмета — первое число из четырёх у каждой точки.
    pub const fn answer(&self) -> TensorId {
        self.answer
    }

    /// Сторона куска в точках.
    pub const fn side(&self) -> u32 {
        self.side
    }
}

impl Model for MatteModel {
    /// Папка с файлами модели.
    type Key = PathBuf;

    fn load(gpu: &Gpu, folder: &Self::Key) -> Result<Self> {
        let [weights] = open_files(folder, FILES)?;
        Self::build(gpu, &weights)
    }

    fn bytes(&self) -> u64 {
        self.network.bytes()
    }

    fn is_held(&self) -> bool {
        Arc::strong_count(&self.network) > 1
    }
}
