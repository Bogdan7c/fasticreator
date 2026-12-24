//! Вся модель под один размер кадра.
use super::{depth, mould::mould, see::see};
use crate::{
    error::Result,
    network::{Network, NetworkBuilder, Shape, TensorId},
    picture::Grid,
    shelf::Model,
    weights::{Weights, open_files},
};
use gpu::Gpu;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Сторона плитки в точках.
pub(super) const TILE: u32 = 14;

/// Какая сеть лежит в папке модели.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Design {
    /// Depth Anything 3: глубина и объектив.
    Depth,
    /// MoGe-2: наклон, место и небо.
    Relief,
}

impl Design {
    const ALL: [Self; 2] = [Self::Depth, Self::Relief];

    /// Имя файла весов, под которым сеть раздаёт Hugging Face.
    pub(super) const fn file(self) -> &'static str {
        match self {
            Self::Depth => "model.safetensors",
            Self::Relief => "model.pt",
        }
    }

    /// Сети различаются по файлу. В пустой папке ждём первую: её файл и назовёт ошибка.
    pub(super) fn of(folder: &Path) -> Self {
        let mut all = Self::ALL.into_iter();
        let here = all.find(|design| folder.join(design.file()).exists());
        here.unwrap_or(Self::ALL[0])
    }

    /// На сколько плиток делить кадр. Больше — точнее края, но дольше счёт. MoGe-2 учили на числе от 1200 до 3600.
    /// Второй сети хватает меньшего: на снимках с лазерным замером наклон от размера кадра почти не зависит, а на
    /// меньшем кадре пропадают мелкие вещи. Больше 1300 не поместилось бы в одно задание видеокарты.
    const fn tiles(self) -> f64 {
        match self {
            Self::Depth => 1000.0,
            Self::Relief => 3600.0,
        }
    }

    /// Где внутри своей клетки стоит точка ответа, в долях клетки. MoGe-2 мы считаем через точку, и остаётся та,
    /// что левее и выше середины.
    pub(super) const fn seat(self) -> f64 {
        match self {
            Self::Depth => 0.5,
            Self::Relief => 0.25,
        }
    }
}

/// На сколько плиток поделён кадр.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Tiles {
    pub(super) across: u32,
    pub(super) down: u32,
}

impl Tiles {
    /// Плитки почти квадратные, поэтому их число по сторонам зависит от формы кадра.
    pub(super) fn for_picture(design: Design, size: gpu::Size) -> Self {
        let aspect = f64::from(size.width) / f64::from(size.height);
        Self::about(design.tiles(), aspect)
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
pub(super) struct ReliefModel {
    pub(super) network: Arc<Network>,
    /// Точки кадра: красный, зелёный, синий и пустой канал.
    pub(super) picture: TensorId,
    pub(super) answer: TensorId,
    /// Точек в ответе по сторонам.
    pub(super) grid: Grid,
}

impl ReliefModel {
    pub(super) fn build(gpu: &Gpu, design: Design, weights: &[u8], tiles: Tiles) -> Result<Self> {
        let weights = Weights::read(weights)?;
        let mut network = NetworkBuilder::new("relief", 1);
        let picture = network.tensor(Shape {
            places: tiles.picture().places(),
            channels: 4,
        });
        let (answer, grid) = match design {
            Design::Depth => depth::survey(&mut network, &weights, picture, tiles)?,
            Design::Relief => {
                let seen = see(&mut network, &weights, picture, tiles)?;
                mould(&mut network, &weights, seen, tiles.grid())?
            }
        };
        Ok(Self {
            network: Arc::new(network.finish(gpu)?),
            picture,
            answer,
            grid,
        })
    }
}

impl Model for ReliefModel {
    /// Папка с файлами модели, какая в ней сеть и форма кадра: сеть собирается под неё.
    type Key = (PathBuf, Design, Tiles);

    fn load(gpu: &Gpu, (folder, design, tiles): &Self::Key) -> Result<Self> {
        let [weights] = open_files(folder, [design.file()])?;
        Self::build(gpu, *design, &weights, *tiles)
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
            let size = gpu::Size { width, height };
            let Tiles { across, down } = Tiles::for_picture(Design::Relief, size);
            [across, down]
        };
        assert_eq!(tiles(3840, 2160), [80, 45]);
        assert_eq!(tiles(1080, 1920), [45, 80]);
        assert_eq!(tiles(1000, 1000), [60, 60]);
        assert_eq!(tiles(100_000, 2), [240, 1]);
        let whole = gpu::Size {
            width: 1920,
            height: 1080,
        };
        let Tiles { across, down } = Tiles::for_picture(Design::Depth, whole);
        assert_eq!([across, down], [42, 24]);
    }
}
