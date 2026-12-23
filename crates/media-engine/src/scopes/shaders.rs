//! Собранные шейдеры приборов и раскладка их общего буфера.
use crate::{color_range, error::Result};
use gpu::{ComputePipeline, ComputeSpec, Gpu};

/// Раскладка счётчиков: та же, что в `bins.wgsl`.
pub(super) mod bins {
    pub(crate) const COLUMNS: u32 = 512;
    pub(crate) const PLANES: u32 = 4;
    const LEVELS: u64 = 256;
    const WAVE: u64 = COLUMNS as u64 * LEVELS * PLANES as u64;
    const HISTOGRAM: u64 = LEVELS * PLANES as u64;
    const MARKS: u64 = COLUMNS as u64 * 3;
    /// Где лежат итоги по кадру, в байтах от начала.
    pub(crate) const TOTALS_AT: u64 = (WAVE + LEVELS * LEVELS + HISTOGRAM + MARKS) * 4;
    /// Пересвеченные, провалившиеся и все посчитанные точки.
    pub(crate) const TOTALS_BYTES: u64 = 12;
    const EDGES: u64 = COLUMNS as u64 * PLANES as u64 * 2 * 4;
    pub(crate) const BYTES: u64 = TOTALS_AT + TOTALS_BYTES + EDGES;
}

pub(super) struct Shaders {
    pub(super) count: ComputePipeline,
    pub(super) summary: ComputePipeline,
    pub(super) edges: ComputePipeline,
    pub(super) paint: ComputePipeline,
    pub(super) probe: ComputePipeline,
    pub(super) reading: ComputePipeline,
    pub(super) tones: ComputePipeline,
}

impl Shaders {
    /// Отдаёт собранные шейдеры, а в первый раз собирает их.
    pub(super) fn ready<'a>(place: &'a mut Option<Self>, gpu: &Gpu) -> Result<&'a Self> {
        match place {
            Some(ready) => Ok(ready),
            None => Ok(place.insert(Self::build(gpu)?)),
        }
    }

    fn build(gpu: &Gpu) -> Result<Self> {
        let build = |label, text| {
            let bins = include_str!("shaders/bins.wgsl");
            let (numbers, range) = (super::signal::wgsl(), color_range::WGSL);
            let tones = super::tones::wgsl();
            let wgsl = format!("{numbers}{tones}{bins}\n{range}\n{text}");
            gpu.create_compute_pipeline(&ComputeSpec {
                label,
                wgsl: &wgsl,
                entry: "main",
            })
        };
        Ok(Self {
            count: build("scopes/count", include_str!("shaders/count.wgsl"))?,
            summary: build("scopes/summary", include_str!("shaders/summary.wgsl"))?,
            edges: build("scopes/edges", include_str!("shaders/edges.wgsl"))?,
            paint: build("scopes/paint", include_str!("shaders/paint.wgsl"))?,
            probe: build("scopes/probe", include_str!("shaders/probe.wgsl"))?,
            reading: build("scopes/reading", include_str!("shaders/reading.wgsl"))?,
            tones: build("scopes/tones", include_str!("shaders/tones.wgsl"))?,
        })
    }
}
