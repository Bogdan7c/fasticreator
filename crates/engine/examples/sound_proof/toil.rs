//! Чужая работа рядом со звуком: ею изображают занятую видеокарту.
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
/// Дольше одну отправку ждать незачем: видеокарта столько не считает.
const WAIT: Duration = Duration::from_secs(20);
/// Длиннее одной отправки не делают: за четыре секунды подряд amdgpu сбрасывает очередь, и страдают все.
const LONGEST: Duration = Duration::from_millis(400);

/// Чужие вычисления: в какой полосе, сколько длится одна отправка и как часто они идут; `None` — подряд.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Toil {
    pub lane: Lane,
    pub work: Duration,
    pub every: Option<Duration>,
}

impl Toil {
    /// Сколько на самом деле займёт одна отправка: длиннее [`LONGEST`] не делают, сколько бы ни просили.
    fn length(self) -> Duration {
        self.work.min(LONGEST)
    }

    pub const fn told(self) -> &'static str {
        match self.lane {
            Lane::Picture => "чужих отправок в полосе кадра",
            Lane::Background => "чужих отправок в фоновой полосе",
            Lane::Sound => "чужих отправок в полосе звука",
        }
    }
}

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

    pub fn toils(self) -> Vec<Toil> {
        match self {
            Self::Nothing => Vec::new(),
            Self::PictureAndNetwork => vec![
                Toil {
                    lane: Lane::Picture,
                    work: Duration::from_millis(12),
                    every: Some(Duration::from_micros(16_667)),
                },
                Toil {
                    lane: Lane::Background,
                    work: Duration::from_millis(20),
                    every: None,
                },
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
        let work = match lane {
            Lane::Picture => {
                let mut recorder = self.gpu.recorder().unwrap();
                recorder.dispatch(&pass).unwrap();
                return recorder.submit().unwrap();
            }
            Lane::Background => self.gpu.computation(),
            Lane::Sound => self.gpu.sound_computation(),
        };
        let mut work = work.unwrap();
        work.dispatch(&pass).unwrap();
        work.submit().unwrap()
    }

    /// Занимает полосу, пока не скажут хватит. Впереди всегда стоит ещё одна отправка: очередь не пустеет. Отвечает, сколько их было.
    pub fn keep_busy(&self, toil: Toil, enough: &AtomicBool) -> usize {
        let Toil { lane, every, .. } = toil;
        let numbers = self.numbers();
        let length = toil.length().as_secs_f64();
        let rounds = (self.rounds_per_millisecond * length * 1e3) as u32;
        let mut previous = None;
        let mut times = 0;
        while !enough.load(Ordering::Relaxed) {
            let began = Instant::now();
            let sent = self.send(lane, &numbers, rounds);
            times += 1;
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
        times
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_submission_is_longer_than_the_card_can_bear() {
        let toil = |milliseconds| Toil {
            lane: Lane::Background,
            work: Duration::from_millis(milliseconds),
            every: None,
        };
        assert_eq!(toil(20).length(), Duration::from_millis(20));
        assert_eq!(toil(4_000).length(), LONGEST);
    }
}
