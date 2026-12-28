//! Чужая нагрузка в очереди звука: ею изображают занятую видеокарту.
use super::*;
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Purpose};
use std::{
    sync::{
        PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// Видеокарта на все проверки одна. Кто нарочно занимает её, делает это в одиночку: иначе сосед, которому нужна карта
/// вовремя, проверял бы чужую нагрузку.
static CARD: RwLock<()> = RwLock::new(());

/// Держат проверки, которым нужна карта, успевающая к сроку.
pub(super) fn punctual_card() -> RwLockReadGuard<'static, ()> {
    CARD.read().unwrap_or_else(PoisonError::into_inner)
}

/// Чужая долгая работа в очереди звука: за ней стоят все блоки, отправленные позже.
pub(super) struct Toil {
    pipeline: ComputePipeline,
    numbers: Buffer,
    /// Сколько оборотов видеокарта делает за миллисекунду.
    rounds_a_millisecond: f64,
    _alone: RwLockWriteGuard<'static, ()>,
}

struct FreeInTheEnd<'a>(&'a AtomicBool);

impl Drop for FreeInTheEnd<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Дольше одна отправка карту не держит. На настоящей драйвер через две секунды счёл бы её зависшей и сбросил всю очередь вместе
/// с соседями по машине, поэтому долгую занятость набирают из коротких.
const LONGEST_JOB: Duration = Duration::from_millis(400);

const NUMBERS: u32 = 1024;
const TOIL: &str = "
@group(0) @binding(0) var<storage, read_write> numbers: array<u32>;
@group(0) @binding(1) var<storage, read> rounds: array<u32>;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
    var number = numbers[id.x] + id.x;
    for (var round = 0u; round < rounds[0]; round++) { number = number * 1664525u + 1013904223u; }
    numbers[id.x] = number;
}";

impl Toil {
    pub(super) fn new(gpu: &Gpu) -> Self {
        let spec = ComputeSpec {
            label: "toil",
            wgsl: TOIL,
            entry: "main",
        };
        let mut toil = Self {
            pipeline: gpu.create_compute_pipeline(&spec).unwrap(),
            numbers: gpu
                .create_storage(Purpose::Tensor, u64::from(NUMBERS) * 4)
                .unwrap(),
            rounds_a_millisecond: 1.0,
            _alone: CARD.write().unwrap_or_else(PoisonError::into_inner),
        };
        const TRIAL: f64 = 2_000_000.0;
        // Судят по лучшей попытке: соседи по машине мешают измерить, а работа не должна выйти короче обещанной.
        let trials = (0..5).map(|_| {
            let began = Instant::now();
            let sent = toil.send(gpu, TRIAL);
            gpu.wait(sent, Duration::from_secs(20)).unwrap();
            began.elapsed()
        });
        let best = trials.min().unwrap();
        toil.rounds_a_millisecond = TRIAL / (best.as_secs_f64() * 1000.0);
        toil
    }

    fn send(&self, gpu: &Gpu, rounds: f64) -> gpu::Submission {
        let count = gpu.create_host_input(Purpose::Tensor, 4).unwrap();
        let rounds = (rounds as u32).to_ne_bytes();
        assert_eq!(count.write(gpu, 0, &rounds).unwrap(), gpu::HostAccess::Done);
        let mut work = gpu.sound_computation().unwrap();
        work.dispatch(&Dispatch {
            pipeline: &self.pipeline,
            textures: &[],
            buffers: &[&self.numbers, count.buffer()],
            parameters: &[],
            groups: [NUMBERS / 64, 1, 1],
        })
        .unwrap();
        work.submit().unwrap()
    }

    /// Занимает очередь звука на столько, а на занятой машине и дольше. Отдаёт последнюю отправку: с нею очередь и освободится.
    pub(super) fn occupy(&self, gpu: &Gpu, length: Duration) -> gpu::Submission {
        let jobs = length.as_secs_f64() / LONGEST_JOB.as_secs_f64();
        let jobs = jobs.ceil().max(1.0);
        let milliseconds = length.as_secs_f64() * 1000.0 / jobs;
        let rounds = self.rounds_a_millisecond * milliseconds;
        let mut last = self.send(gpu, rounds);
        for _ in 1..jobs as u32 {
            last = self.send(gpu, rounds);
        }
        last
    }

    /// Держит очередь полной отправками по `length`, пока идёт `work`: перед каждым блоком стоит чужая работа.
    pub(super) fn crowd(&self, gpu: &Gpu, length: Duration, work: impl FnOnce()) {
        let is_enough = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut previous = None;
                while !is_enough.load(Ordering::Relaxed) {
                    let sent = self.occupy(gpu, length);
                    if let Some(previous) = previous.replace(sent) {
                        gpu.wait(previous, Duration::from_secs(20)).unwrap();
                    }
                }
            });
            // Проверка внутри может отказать, и тогда очередь обязана освободиться сама.
            let _free = FreeInTheEnd(&is_enough);
            std::thread::sleep(3 * length);
            work();
        });
    }
}
