//! Успевает ли звук к сроку, когда видеокарта занята: своя полоса против очереди кадра.
//!
//! По этому замеру выбирают, где жить полосе звука (`QueuePlaces::spare_queue`). «Очередь кадра» — та же очередь
//! железа, которая досталась бы звуку, если бы он делил её с кадром. Звуковая карта не нужна: блоки считаются по
//! расписанию проигрывателя, но никуда не играются. Запуск:
//! `cargo run --release -p gpu --example sound_latency [сколько блоков]`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use gpu::*;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(20);
/// Блоков на строку таблицы: около трёх секунд звука.
const USUAL_BLOCKS: usize = 300;

/// Блок стерео: столько же отсчётов обычно просит звуковая карта.
const FRAMES: u32 = 512;
const SAMPLES: u32 = FRAMES * 2;
const RATE: u32 = 48_000;

/// Один проход обработки: `x * first + second`.
const PROCESSING: &str = "
@group(0) @binding(0) var<storage, read> source: array<f32>;
@group(0) @binding(1) var<storage, read_write> result: array<f32>;
var<immediate> line: vec2f;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x < arrayLength(&result) { result[id.x] = source[id.x] * line.x + line.y; }
}";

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

/// Чем занята видеокарта, пока считается звук.
#[derive(Clone, Copy, PartialEq)]
enum Load {
    Nothing,
    /// Кадр: большую часть каждого такта экрана.
    Picture,
    /// Нейросеть или физика: подряд, без пауз.
    Background,
    Both,
}

impl Load {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Nothing, "ничем"),
        (Self::Picture, "кадром"),
        (Self::Background, "нейросетью"),
        (Self::Both, "кадром и нейросетью"),
    ];

    /// Какими полосами и как занимать видеокарту.
    fn toils(self) -> Vec<Toil> {
        let picture = Toil {
            lane: Lane::Picture,
            work: Duration::from_millis(12),
            every: Some(Duration::from_micros(16_667)),
        };
        let background = Toil {
            lane: Lane::Background,
            work: Duration::from_millis(20),
            every: None,
        };
        match self {
            Self::Nothing => Vec::new(),
            Self::Picture => vec![picture],
            Self::Background => vec![background],
            Self::Both => vec![picture, background],
        }
    }
}

/// Повторяющаяся чужая работа.
struct Toil {
    lane: Lane,
    /// Сколько длится одна отправка.
    work: Duration,
    /// `None`: следующая сразу за прошлой.
    every: Option<Duration>,
}

struct Bench {
    gpu: Gpu,
    processing: ComputePipeline,
    toil: ComputePipeline,
    /// Сколько повторов успевает нагрузка за миллисекунду.
    rounds_per_millisecond: f64,
}

impl Bench {
    fn open() -> Self {
        let gpu = Gpu::headless(Validation::from_environment()).expect("нужен Vulkan 1.3");
        let pipeline = |wgsl| {
            gpu.create_compute_pipeline(&ComputeSpec {
                label: "замер",
                wgsl,
                entry: "main",
            })
            .unwrap()
        };
        let mut bench = Self {
            processing: pipeline(PROCESSING),
            toil: pipeline(TOIL),
            gpu: gpu.clone(),
            rounds_per_millisecond: 1.0,
        };
        bench.rounds_per_millisecond = bench.measured_speed();
        bench
    }

    /// Первая отправка разгоняет видеокарту, по второй судят о скорости.
    fn measured_speed(&self) -> f64 {
        const ROUNDS: u32 = 2_000;
        let numbers = self.numbers();
        let mut spent = Duration::ZERO;
        for _ in 0..2 {
            let started = Instant::now();
            let sent = self.toil_once(Lane::Background, &numbers, ROUNDS);
            self.gpu.wait(sent, WAIT).unwrap();
            spent = started.elapsed();
        }
        f64::from(ROUNDS) / (spent.as_secs_f64() * 1e3)
    }

    fn numbers(&self) -> Buffer {
        let bytes = u64::from(TOILERS) * 4;
        self.gpu.create_storage(Purpose::Tensor, bytes).unwrap()
    }

    /// Записывает вычисления в полосу и отправляет их.
    fn send(&self, lane: Lane, passes: &[Dispatch<'_>]) -> Submission {
        if lane == Lane::Picture {
            let mut recorder = self.gpu.recorder().unwrap();
            for pass in passes {
                recorder.dispatch(pass).unwrap();
            }
            return recorder.submit().unwrap();
        }
        let mut work = match lane {
            Lane::Sound => self.gpu.sound_computation(),
            _ => self.gpu.computation(),
        }
        .unwrap();
        for pass in passes {
            work.dispatch(pass).unwrap();
        }
        work.submit().unwrap()
    }

    fn toil_once(&self, lane: Lane, numbers: &Buffer, rounds: u32) -> Submission {
        let pass = Dispatch {
            pipeline: &self.toil,
            textures: &[],
            buffers: &[numbers],
            parameters: &rounds.to_ne_bytes(),
            groups: [TOILERS / 64, 1, 1],
        };
        self.send(lane, &[pass])
    }

    /// Занимает видеокарту, пока не скажут хватит. Впереди всегда стоит ещё одна отправка: очередь не пустеет.
    fn keep_busy(&self, toil: &Toil, enough: &AtomicBool) {
        let numbers = self.numbers();
        let rounds = self.rounds_per_millisecond * toil.work.as_secs_f64() * 1e3;
        let mut previous = None;
        while !enough.load(Ordering::Relaxed) {
            let started = Instant::now();
            let sent = self.toil_once(toil.lane, &numbers, rounds as u32);
            if let Some(previous) = previous.replace(sent) {
                self.gpu.wait(previous, WAIT).unwrap();
            }
            if let Some(every) = toil.every {
                thread::sleep(every.saturating_sub(started.elapsed()));
            }
        }
        if let Some(previous) = previous {
            self.gpu.wait(previous, WAIT).unwrap();
        }
    }

    /// Сколько прошло от входа каждого блока до его выхода.
    fn play(&self, lane: Lane, blocks: usize) -> Vec<Duration> {
        let bytes = u64::from(SAMPLES) * 4;
        let input = self.gpu.create_host_input(Purpose::Sound, bytes).unwrap();
        let output = self.gpu.create_host_output(Purpose::Sound, bytes).unwrap();
        let between = [(); 2].map(|()| self.gpu.create_storage(Purpose::Sound, bytes).unwrap());
        let line: Vec<u8> = [0.5f32, 0.0].iter().flat_map(|n| n.to_ne_bytes()).collect();
        // Генератор, обработка и сведение.
        let steps = [
            [input.buffer(), &between[0]],
            [&between[0], &between[1]],
            [&between[1], output.buffer()],
        ];
        let passes = steps.each_ref().map(|buffers| Dispatch {
            pipeline: &self.processing,
            textures: &[],
            buffers,
            parameters: &line,
            groups: [SAMPLES.div_ceil(64), 1, 1],
        });
        let mut samples = vec![0; bytes as usize];
        let started = Instant::now();
        (0..blocks as u32)
            .map(|block| {
                let due = started + block_length() * block;
                thread::sleep(due.saturating_duration_since(Instant::now()));
                let begun = Instant::now();
                let written = input.write(&self.gpu, 0, &samples).unwrap();
                assert_eq!(written, HostAccess::Done);
                let sent = self.send(lane, &passes);
                assert_eq!(self.gpu.wait_for(sent, WAIT).unwrap(), Readiness::Ready);
                let read = output.read_into(&self.gpu, 0, &mut samples).unwrap();
                assert_eq!(read, HostAccess::Done);
                begun.elapsed()
            })
            .collect()
    }

    fn measure(&self, load: Load, lane: Lane, blocks: usize) -> Vec<Duration> {
        let enough = AtomicBool::new(false);
        let mut delays = thread::scope(|scope| {
            for toil in load.toils() {
                let enough = &enough;
                scope.spawn(move || self.keep_busy(&toil, enough));
            }
            // Нагрузка успевает встать в очередь раньше первого блока.
            thread::sleep(Duration::from_millis(100));
            let delays = self.play(lane, blocks);
            enough.store(true, Ordering::Relaxed);
            delays
        });
        delays.sort_unstable();
        delays
    }
}

/// Столько звучит один блок: дольше его считать нельзя.
fn block_length() -> Duration {
    Duration::from_secs(1) * FRAMES / RATE
}

fn main() {
    let blocks = std::env::args()
        .nth(1)
        .map_or(USUAL_BLOCKS, |blocks| blocks.parse().expect("число блоков"));
    assert!(blocks > 0, "нужен хотя бы один блок");
    let bench = Bench::open();
    println!("{}", bench.gpu.card());
    for lane in Lane::ALL {
        println!("{lane:?}: {:?}", bench.gpu.lane_seat(lane));
    }
    println!(
        "Блок {FRAMES} отсчётов, {:.1} мс\n",
        milliseconds(block_length())
    );
    println!(
        "| Видеокарта занята | Звук идёт | Обычно, мс | 99 из 100, мс | Худшее, мс | Опоздало |"
    );
    println!("|---|---|---:|---:|---:|---:|");
    for (load, busy_with) in Load::ALL {
        for (lane, route) in [
            (Lane::Sound, "своей полосой"),
            (Lane::Picture, "очередью кадра"),
        ] {
            let delays = bench.measure(load, lane, blocks);
            let at = |share: usize| milliseconds(delays[(delays.len() - 1) * share / 100]);
            let late = delays.iter().filter(|delay| **delay > block_length());
            println!(
                "| {busy_with} | {route} | {:.2} | {:.2} | {:.2} | {} из {blocks} |",
                at(50),
                at(99),
                at(100),
                late.count()
            );
        }
    }
    assert_eq!(bench.gpu.complaints(), Vec::<String>::new());
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}
