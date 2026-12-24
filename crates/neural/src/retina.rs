//! Кадр из видеопамяти на вход сети: сжать до нужного размера и привести яркость.
use crate::{error::Result, picture::Grid};
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Submission, Texture};
use std::sync::Arc;

/// Чисел на точку: красный, зелёный, синий и пустое.
const CHANNELS: u64 = 4;

/// К какой яркости приучена сеть: каналы сдвигают на среднее и делят на разброс.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Light {
    mean: [f32; 3],
    spread: [f32; 3],
}

impl Light {
    /// Средняя яркость и разброс каналов у набора ImageNet.
    pub(crate) const IMAGENET: Self = Self {
        mean: [0.485, 0.456, 0.406],
        spread: [0.229, 0.224, 0.225],
    };
    /// Чёрное — минус единица, белое — единица.
    pub(crate) const EVEN: Self = Self {
        mean: [0.5; 3],
        spread: [0.5; 3],
    };

    /// Чёрное — ноль, белое — `white`.
    pub(crate) const fn up_to(white: f32) -> Self {
        Self {
            mean: [0.0; 3],
            spread: [1.0 / white; 3],
        }
    }
}

/// Место для одного кадра и шейдер, который его туда кладёт.
pub(crate) struct Retina {
    pipeline: ComputePipeline,
    grid: Grid,
    points: Arc<Buffer>,
}

impl Retina {
    /// Занимает память. Если её не хватает, отказывает до выделения.
    pub(crate) fn new(gpu: &Gpu, label: &str, grid: Grid, light: Light) -> Result<Self> {
        let Grid { width, height } = grid;
        let wgsl = format!(
            "const WIDTH = {width}u;\nconst HEIGHT = {height}u;\n\
             const MEAN = {};\nconst SPREAD = {};\n{}",
            colour(light.mean),
            colour(light.spread),
            include_str!("shaders/retina.wgsl")
        );
        let pipeline = gpu.create_compute_pipeline(&ComputeSpec {
            label: &format!("{label}/retina"),
            wgsl: &wgsl,
            entry: "main",
        })?;
        let bytes = u64::from(grid.places()) * CHANNELS * size_of::<f32>() as u64;
        gpu.make_room(bytes)?;
        Ok(Self {
            pipeline,
            grid,
            points: Arc::new(gpu.create_storage(Purpose::Tensor, bytes)?),
        })
    }

    /// Точки кадра строка за строкой. Готовы после записи, которую отдал [`Self::show`].
    pub(crate) const fn points(&self) -> &Arc<Buffer> {
        &self.points
    }

    /// Отправляет кадр. На процессор он не попадает.
    pub(crate) fn show(&self, gpu: &Gpu, label: &str, picture: &Texture) -> Result<Submission> {
        /// Точек в стороне одной группы шейдера.
        const GROUP: u32 = 8;
        let mut recorder = gpu.recorder()?;
        let span = recorder.begin_span(label);
        recorder.dispatch(&Dispatch {
            pipeline: &self.pipeline,
            textures: &[picture],
            buffers: &[&*self.points],
            parameters: &[],
            groups: [
                self.grid.width.div_ceil(GROUP),
                self.grid.height.div_ceil(GROUP),
                1,
            ],
        })?;
        recorder.end_span(span);
        Ok(recorder.submit()?)
    }
}

fn colour([red, green, blue]: [f32; 3]) -> String {
    format!("vec3f({red:?}, {green:?}, {blue:?})")
}
