//! Вся модель: четыре сети, которые работают друг за другом.
use super::{
    FILES, PICTURE_SIDE, decide::Decide, image::Image, recall::Recall, remember::Remember,
    sizes::Sizes,
};
use crate::{
    error::Result,
    network::Network,
    shelf::Model,
    weights::{Weights, open_files},
};
use gpu::Gpu;
use std::{path::PathBuf, sync::Arc};

/// Модель, которая держит предмет.
pub struct FollowModel {
    pub(super) sizes: Sizes,
    pub(super) image: Image,
    pub(super) recall: Recall,
    pub(super) decide: Decide,
    pub(super) remember: Remember,
}

impl FollowModel {
    /// `picture` — сторона кадра, который увидит сеть.
    pub(super) fn build(gpu: &Gpu, weights: &[u8], picture: u32) -> Result<Self> {
        let weights = Weights::read(weights)?;
        let sizes = Sizes::read(&weights, picture)?;
        Ok(Self {
            sizes,
            image: Image::build(gpu, &weights, sizes)?,
            recall: Recall::build(gpu, &weights, sizes)?,
            decide: Decide::build(gpu, &weights, sizes)?,
            remember: Remember::build(gpu, &weights, sizes)?,
        })
    }

    fn networks(&self) -> [&Arc<Network>; 4] {
        [
            &self.image.network,
            &self.recall.network,
            &self.decide.network,
            &self.remember.network,
        ]
    }
}

impl Model for FollowModel {
    /// Папка с файлами модели.
    type Key = PathBuf;

    fn load(gpu: &Gpu, folder: &PathBuf) -> Result<Self> {
        let [weights] = open_files(folder, FILES)?;
        Self::build(gpu, &weights, PICTURE_SIDE)
    }

    fn bytes(&self) -> u64 {
        self.networks().iter().map(|network| network.bytes()).sum()
    }

    fn is_held(&self) -> bool {
        let mut networks = self.networks().into_iter();
        networks.any(|network| Arc::strong_count(network) > 1)
    }
}
