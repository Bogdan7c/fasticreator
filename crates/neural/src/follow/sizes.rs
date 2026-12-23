//! Размеры сети, вычитанные из весов: у крошечной модели из тестов они свои.
use crate::{
    error::{NeuralError, Result},
    picture::Grid,
    weights::Weights,
};

/// Во сколько раз самые мелкие признаки меньше кадра.
const COARSE: u32 = 16;
/// Сторона квадрата мелких признаков, закреплённого за одним местом памяти.
const WINDOW: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sizes {
    /// Сторона кадра в точках.
    pub(super) picture: u32,
    /// Каналов у признаков кадра.
    pub(super) width: u32,
    /// Каналов у памяти о предмете.
    pub(super) memory: u32,
    /// Мест в памяти об одном кадре, которые смотрят на весь кадр.
    pub(super) free: u32,
    /// Мест в памяти, за каждым из которых закреплён свой квадрат кадра: столько по стороне.
    pub(super) tied: u32,
    /// Сколько кадров помнится целиком.
    pub(super) frames: u32,
}

impl Sizes {
    pub(super) fn read(weights: &Weights<'_>) -> Result<Self> {
        let axis = |name: &str, axis: usize| -> Result<u32> {
            let shape = weights.shape(name)?;
            let side = shape.get(axis).copied().unwrap_or_default();
            u32::try_from(side).map_err(|error| NeuralError::Weights(format!("{name}: {error}")))
        };
        let tied = axis("spatial_perceiver.latents_2d", 0)?;
        let sizes = Self {
            picture: tied.isqrt() * WINDOW * COARSE,
            width: axis("no_memory_embedding", 2)?,
            memory: axis("spatial_perceiver.latents_1d", 1)?,
            free: axis("spatial_perceiver.latents_1d", 0)?,
            tied: tied.isqrt(),
            frames: axis("memory_temporal_positional_encoding", 0)?,
        };
        let fits = sizes.tied * sizes.tied == tied
            && tied > 0
            && sizes.memory > 0
            && sizes.width.is_multiple_of(sizes.memory)
            && sizes.frames > 1;
        if !fits {
            return Err(NeuralError::Weights(format!(
                "размеры не сходятся: {sizes:?}"
            )));
        }
        Ok(sizes)
    }

    /// Самые мелкие признаки.
    pub(super) const fn coarse(self) -> Grid {
        Grid::square(self.picture / COARSE)
    }

    /// Самые подробные признаки; такого же размера и найденный предмет.
    pub(super) const fn fine(self) -> Grid {
        Grid::square(self.picture / 4)
    }

    /// Мест в памяти об одном кадре.
    pub(super) const fn kept(self) -> u32 {
        self.free + self.tied * self.tied
    }

    /// На сколько мест памяти делятся приметы предмета.
    pub(super) const fn pieces(self) -> u32 {
        self.width / self.memory
    }
}
