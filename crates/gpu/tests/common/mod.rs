//! Общее для проверок замеров и звука: видеокарта со строгой проверкой и долгая работа.
use gpu::*;
use std::time::Duration;

/// Дольше исправная видеокарта ничего из этих проверок не считает, даже если её изображает процессор.
pub const WAIT: Duration = Duration::from_secs(20);

/// Видеокарта теста. При уничтожении проверяет, что нарушений Vulkan не было.
pub struct Strict(pub Gpu);

impl std::ops::Deref for Strict {
    type Target = Gpu;
    fn deref(&self) -> &Gpu {
        &self.0
    }
}

impl Drop for Strict {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.0.wait_idle(WAIT).unwrap();
            assert_eq!(self.0.complaints(), Vec::<String>::new());
        }
    }
}

pub fn open() -> Strict {
    Strict(
        Gpu::headless(Validation::Strict).expect("для проверки нужны Vulkan 1.3 и слой проверки"),
    )
}

pub fn pipeline(gpu: &Gpu, wgsl: &str) -> ComputePipeline {
    gpu.create_compute_pipeline(&ComputeSpec {
        label: "проверка",
        wgsl,
        entry: "main",
    })
    .unwrap()
}

/// Перемешивает числа долго и бессмысленно: пока это считается, срок успевает выйти.
const TOIL: &str = "
@group(0) @binding(0) var<storage, read_write> numbers: array<u32>;
var<immediate> rounds: u32;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
    var number = numbers[id.x] + id.x;
    for (var round = 0u; round < rounds; round++) {
        number = number * 1664525u + 1013904223u;
    }
    numbers[id.x] = number;
}";

/// Долгая работа на своём буфере.
pub struct Toil {
    pipeline: ComputePipeline,
    numbers: Buffer,
}

impl Toil {
    /// Чисел мало, а повторов много: так и настоящая видеокарта не справится мгновенно.
    const NUMBERS: u32 = 1024;

    pub fn new(gpu: &Gpu) -> Self {
        Self {
            pipeline: pipeline(gpu, TOIL),
            numbers: gpu
                .create_storage(Purpose::Tensor, u64::from(Self::NUMBERS) * 4)
                .unwrap(),
        }
    }

    /// Записывает один проход; `rounds` — сколько раз перемешать каждое число.
    pub fn record(&self, rounds: u32, dispatch: impl FnOnce(&Dispatch<'_>) -> Result<()>) {
        dispatch(&Dispatch {
            pipeline: &self.pipeline,
            textures: &[],
            buffers: &[&self.numbers],
            parameters: &rounds.to_ne_bytes(),
            groups: [Self::NUMBERS / 64, 1, 1],
        })
        .unwrap();
    }
}
