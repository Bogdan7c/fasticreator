//! Чужая работа рядом со звуком: ею изображают занятую видеокарту.
use super::WAIT;
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Gpu, Lane, Purpose};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

/// Нагрузка: нитей столько, что ни один блок видеокарты не простаивает.
const TOIL: &str = "
@group(0) @binding(0) var<storage, read_write> numbers: array<u32>;
var<immediate> rounds: u32;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
    var number = numbers[id.x] + id.x;
    for (var round = 0u; round < rounds; round++) { number = number * 1664525u + 1013904223u; }
    numbers[id.x] = number;
}";
const TOILERS: u32 = 1 << 16;

/// Чем занята видеокарта.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Load {
    Nothing,
    PictureAndNetwork,
}

impl Load {
    pub const fn told(self) -> &'static str {
        match self {
            Self::Nothing => "ничем",
            Self::PictureAndNetwork => "кадром и нейросетью",
        }
    }

    /// Полоса, длина одной отправки и как часто они идут; `None` — подряд.
    pub fn toils(self) -> Vec<(Lane, Duration, Option<Duration>)> {
        match self {
            Self::Nothing => Vec::new(),
            Self::PictureAndNetwork => vec![
                (
                    Lane::Picture,
                    Duration::from_millis(12),
                    Some(Duration::from_micros(16_667)),
                ),
                (Lane::Background, Duration::from_millis(20), None),
            ],
        }
    }
}

pub struct Toiler<'a> {
    gpu: &'a Gpu,
    pipeline: ComputePipeline,
    rounds_per_millisecond: f64,
}

impl<'a> Toiler<'a> {
    pub fn new(gpu: &'a Gpu) -> Self {
        let spec = ComputeSpec {
            label: "нагрузка",
            wgsl: TOIL,
            entry: "main",
        };
        let mut toiler = Self {
            gpu,
            pipeline: gpu.create_compute_pipeline(&spec).unwrap(),
            rounds_per_millisecond: 1.0,
        };
        const ROUNDS: u32 = 2_000;
        let numbers = toiler.numbers();
        // Первая отправка разгоняет видеокарту, по второй судят о скорости.
        for _ in 0..2 {
            let began = Instant::now();
            let sent = toiler.send(Lane::Background, &numbers, ROUNDS);
            gpu.wait(sent, WAIT).unwrap();
            let spent = began.elapsed().as_secs_f64() * 1e3;
            toiler.rounds_per_millisecond = f64::from(ROUNDS) / spent;
        }
        toiler
    }

    fn numbers(&self) -> Buffer {
        let bytes = u64::from(TOILERS) * 4;
        self.gpu.create_storage(Purpose::Tensor, bytes).unwrap()
    }

    fn send(&self, lane: Lane, numbers: &Buffer, rounds: u32) -> gpu::Submission {
        let pass = Dispatch {
            pipeline: &self.pipeline,
            textures: &[],
            buffers: &[numbers],
            parameters: &rounds.to_ne_bytes(),
            groups: [TOILERS / 64, 1, 1],
        };
        if lane == Lane::Picture {
            let mut recorder = self.gpu.recorder().unwrap();
            recorder.dispatch(&pass).unwrap();
            return recorder.submit().unwrap();
        }
        let mut work = self.gpu.computation().unwrap();
        work.dispatch(&pass).unwrap();
        work.submit().unwrap()
    }

    /// Занимает полосу, пока не скажут хватит. Впереди всегда стоит ещё одна отправка: очередь не пустеет.
    pub fn keep_busy(
        &self,
        lane: Lane,
        work: Duration,
        every: Option<Duration>,
        enough: &AtomicBool,
    ) {
        let numbers = self.numbers();
        let rounds = (self.rounds_per_millisecond * work.as_secs_f64() * 1e3) as u32;
        let mut previous = None;
        while !enough.load(Ordering::Relaxed) {
            let began = Instant::now();
            let sent = self.send(lane, &numbers, rounds);
            if let Some(previous) = previous.replace(sent) {
                self.gpu.wait(previous, WAIT).unwrap();
            }
            if let Some(every) = every {
                thread::sleep(every.saturating_sub(began.elapsed()));
            }
        }
        if let Some(previous) = previous {
            self.gpu.wait(previous, WAIT).unwrap();
        }
    }
}
