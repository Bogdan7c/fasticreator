//! Смаз: среднее нескольких кадров, какое увидела бы камера, пока открыт затвор.
use super::MOST_SAMPLES;
use crate::{
    error::Result,
    render::{OriginalFrame, PACKING},
    timeline::PixelSize,
};
use gpu::{
    Buffer, ComputePipeline, ComputeSpec, Dispatch, Format, Gpu, Purpose, Slice, Submission,
    Texture,
};
use std::fmt::Write as _;

/// Точек в стороне группы шейдера.
const GROUP: u32 = 8;

/// Складывает кадры одного размера.
pub(super) struct Smear {
    gpu: Gpu,
    size: PixelSize,
    /// Степень, которая превращает число файла в свет.
    gamma: f64,
    /// Шейдер на каждое число кадров, собранный при первой встрече.
    pipelines: Vec<Option<ComputePipeline>>,
    points: Buffer,
}

impl Smear {
    pub(super) fn new(gpu: &Gpu, size: PixelSize, original: OriginalFrame) -> Result<Self> {
        let points = u64::from(size.width)
            * u64::from(size.height)
            * Format::Rgba16Float.bytes_per_pixel() as u64;
        gpu.make_room(points)?;
        Ok(Self {
            gpu: gpu.clone(),
            size,
            // Числа HDR и Log ближе к шкале глаза, чем к свету: их среднее от настоящего смаза отличается только
            // на самых ярких местах.
            gamma: if original.is_for_screen() {
                color::SCREEN_GAMMA
            } else {
                1.0
            },
            pipelines: vec![None; MOST_SAMPLES as usize + 1],
            points: gpu.create_storage(Purpose::Tensor, points)?,
        })
    }

    /// Среднее кадров. `after` — работы, которые их дописывают.
    pub(super) fn mix(&mut self, pictures: &[Texture], after: &[Submission]) -> Result<Texture> {
        let pipeline = self.pipeline(pictures.len())?;
        let size = self.size.into();
        let mixed = self
            .gpu
            .create_texture(Purpose::Picture, size, Format::Rgba16Float)?;
        let mut recorder = self.gpu.recorder()?;
        for submission in after {
            recorder.after(*submission);
        }
        let span = recorder.begin_span("Плавные кадры: смаз");
        recorder.dispatch(&Dispatch {
            pipeline: &pipeline,
            textures: &pictures.iter().collect::<Vec<_>>(),
            buffers: &[&self.points],
            parameters: &[],
            groups: [
                self.size.width.div_ceil(GROUP),
                self.size.height.div_ceil(GROUP),
                1,
            ],
        })?;
        let whole = Slice {
            buffer: &self.points,
            offset: 0,
        };
        recorder.fill_from(&mixed, whole)?;
        recorder.end_span(span);
        recorder.submit()?;
        Ok(mixed)
    }

    fn pipeline(&mut self, count: usize) -> Result<ComputePipeline> {
        if let Some(Some(known)) = self.pipelines.get(count) {
            return Ok(known.clone());
        }
        let built = self.gpu.create_compute_pipeline(&ComputeSpec {
            label: "smooth/smear",
            wgsl: &shader(count, self.gamma),
            entry: "main",
        })?;
        if let Some(place) = self.pipelines.get_mut(count) {
            *place = Some(built.clone());
        }
        Ok(built)
    }
}

/// Шейдер, который читает сразу все кадры: так им не нужен общий накопитель во весь кадр.
fn shader(count: usize, gamma: f64) -> String {
    let (gain, shift) = PACKING;
    let mut text = String::new();
    let mut sum = String::new();
    for number in 0..count {
        // Запись в строку не бывает неудачной.
        let _ = writeln!(
            text,
            "@group(0) @binding({number}) var picture{number}: texture_2d<f32>;"
        );
        let _ = writeln!(
            sum,
            "    sum += light(textureLoad(picture{number}, id.xy, 0).rgb);"
        );
    }
    let _ = writeln!(
        text,
        "@group(0) @binding({count}) var<storage, read_write> points: array<vec2u>;
const GAIN = {gain:?};
const SHIFT = {shift:?};
const GAMMA = {gamma:?};
const SHARE = {:?};",
        1.0 / count.max(1) as f64
    );
    text.push_str(include_str!("shaders/smear.wgsl"));
    text.replace("    // Кадры\n", &sum)
}
