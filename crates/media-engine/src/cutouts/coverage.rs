//! Крошечная картинка силуэта, по которой обводят контур.
//!
//! Сам кадр процессор не читает: видеокарта сводит каждую точку к одному байту, и обратно приходит только эта доля.
use super::outline::Coverage;
use crate::{error::Result, render::RenderedFrame};
use bytemuck::bytes_of;
use gpu::{ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Slice};
use std::time::Duration;

const SHADER: &str = include_str!("coverage.wgsl");
/// Дольше мелкий кадр не рисует и самая слабая видеокарта.
const PATIENCE: Duration = Duration::from_secs(20);

/// Читает силуэты, нарисованные белым на чёрном.
pub struct CoverageReader {
    gpu: Gpu,
    pipeline: ComputePipeline,
}

impl CoverageReader {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let pipeline = gpu.create_compute_pipeline(&ComputeSpec {
            label: "coverage.wgsl",
            wgsl: SHADER,
            entry: "main",
        })?;
        Ok(Self {
            gpu: gpu.clone(),
            pipeline,
        })
    }

    /// Какая доля каждой точки кадра занята. Ждёт видеокарту: зовут это из фонового потока.
    pub fn read(&self, frame: &RenderedFrame) -> Result<Coverage> {
        let (width, height) = (frame.size.width, frame.size.height);
        // По байту на точку, а слово вмещает четыре.
        let words = width.div_ceil(4);
        let bytes = u64::from(words) * u64::from(height) * 4;
        let told = self.gpu.create_storage(Purpose::Simulation, bytes)?;
        let mut work = self.gpu.recorder()?;
        work.dispatch(&Dispatch {
            pipeline: &self.pipeline,
            textures: &[&frame.texture],
            buffers: &[&told],
            parameters: bytes_of(&words),
            groups: [words.div_ceil(8), height.div_ceil(8), 1],
        })?;
        let whole = Slice {
            buffer: &told,
            offset: 0,
        };
        let told = work.download(whole, bytes)?;
        let submission = work.submit()?;
        let bytes = told.read(&self.gpu, submission, PATIENCE)?;
        let rows = bytes.chunks(words as usize * 4);
        let shares = rows.flat_map(|row| &row[..width as usize]);
        Ok(Coverage {
            width: width as usize,
            shares: shares.map(|share| f32::from(*share) / 255.0).collect(),
        })
    }
}
