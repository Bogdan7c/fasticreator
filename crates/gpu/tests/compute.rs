//! Вычисления и обмен между полосами на настоящем Vulkan со строгой проверкой: она же
//! ловит забытые барьеры и ожидания.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use gpu::*;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);

/// Видеокарта теста. При уничтожении проверяет, что нарушений Vulkan не было.
struct Strict(Gpu);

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

fn open() -> Strict {
    Strict(
        Gpu::headless(Validation::Strict).expect("для проверки нужны Vulkan 1.3 и слой проверки"),
    )
}

/// Прибавляет к каждому числу его соседа справа и параметр.
const NEIGHBOUR: &str = "
@group(0) @binding(0) var<storage, read> source: array<f32>;
@group(0) @binding(1) var<storage, read_write> result: array<f32>;
var<immediate> extra: f32;
@compute @workgroup_size(16) fn main(@builtin(global_invocation_id) id: vec3u) {
    let next = (id.x + 1u) % arrayLength(&source);
    result[id.x] = source[id.x] + source[next] + extra;
}";

/// Перекладывает картинку в буфер, меняя красный и синий местами.
const UNPACK: &str = "
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> result: array<u32>;
@compute @workgroup_size(4, 4) fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(picture);
    result[id.y * size.x + id.x] = pack4x8unorm(textureLoad(picture, id.xy, 0).bgra);
}";

/// Переворачивает все биты цвета, оставляя прозрачность.
const INVERT: &str = "
@group(0) @binding(0) var<storage, read_write> pixels: array<u32>;
@compute @workgroup_size(16) fn main(@builtin(global_invocation_id) id: vec3u) {
    pixels[id.x] ^= 0x00ffffffu;
}";

fn pipeline(gpu: &Gpu, wgsl: &str) -> ComputePipeline {
    gpu.create_compute_pipeline(&ComputeSpec {
        label: "проверка",
        wgsl,
        entry: "main",
    })
    .unwrap()
}

fn bytes(numbers: &[f32]) -> Vec<u8> {
    numbers
        .iter()
        .flat_map(|number| number.to_le_bytes())
        .collect()
}

fn numbers(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect()
}

fn start(buffer: &Buffer) -> Slice<'_> {
    Slice { buffer, offset: 0 }
}

/// Каждое вычисление читает результат прошлого: без барьеров получились бы старые числа.
#[test]
fn dispatches_see_each_others_results() {
    let gpu = open();
    let add = pipeline(&gpu, NEIGHBOUR);
    assert_eq!(
        add.interface().buffers,
        [BufferUse::Reads, BufferUse::Writes]
    );
    let count = 16u64;
    let first = gpu.create_storage(Purpose::Tensor, count * 4).unwrap();
    let second = gpu.create_storage(Purpose::Tensor, count * 4).unwrap();
    let mut computation = gpu.computation().unwrap();
    computation
        .write(start(&first), &bytes(&[1.0; 16]))
        .unwrap();
    // 1 → 3 → 7 → 15 → 31: каждый раз удвоение и ещё единица.
    for (from, to) in [(&first, &second), (&second, &first)].repeat(2) {
        computation
            .dispatch(&Dispatch {
                pipeline: &add,
                textures: &[],
                buffers: &[from, to],
                parameters: &1f32.to_le_bytes(),
                groups: [1, 1, 1],
            })
            .unwrap();
    }
    let result = computation.download(start(&first), count * 4).unwrap();
    let submission = computation.submit().unwrap();
    let read = result.read(&gpu, submission, WAIT).unwrap();
    assert_eq!(numbers(read), [31.0; 16]);
}

/// Данные прошлой записи той же полосы видны следующей, а очистка стирает их.
#[test]
fn buffers_keep_their_content_between_recordings() {
    let gpu = open();
    let buffer = gpu.create_storage(Purpose::Tensor, 8).unwrap();
    let mut writing = gpu.computation().unwrap();
    writing.write(start(&buffer), &bytes(&[2.0, 5.0])).unwrap();
    writing.submit().unwrap();
    let mut reading = gpu.computation().unwrap();
    let kept = reading.download(start(&buffer), 8).unwrap();
    reading.clear(&buffer);
    let cleared = reading.download(start(&buffer), 8).unwrap();
    let submission = reading.submit().unwrap();
    assert_eq!(
        numbers(kept.read(&gpu, submission, WAIT).unwrap()),
        [2.0, 5.0]
    );
    assert_eq!(
        numbers(cleared.read(&gpu, submission, WAIT).unwrap()),
        [0.0, 0.0]
    );
}

/// Кадр → буфер → фоновое вычисление → снова кадр. Пиксели не покидают видеопамять.
#[test]
fn picture_travels_through_background_computation_and_back() {
    let gpu = open();
    let size = Size {
        width: 4,
        height: 4,
    };
    let pixels = [10u8, 20, 30, 255].repeat(16);
    let picture = gpu
        .upload_texture(Purpose::Source, size, Format::Rgba8, &pixels, 16)
        .unwrap();
    let result = gpu
        .create_texture(Purpose::Picture, size, Format::Rgba8)
        .unwrap();
    let shared = gpu.create_storage(Purpose::Tensor, 64).unwrap();
    let (unpack, invert) = (pipeline(&gpu, UNPACK), pipeline(&gpu, INVERT));

    let mut before = gpu.recorder().unwrap();
    before
        .dispatch(&Dispatch {
            pipeline: &unpack,
            textures: &[&picture],
            buffers: &[&shared],
            parameters: &[],
            groups: [1, 1, 1],
        })
        .unwrap();
    let unpacked = before.submit().unwrap();

    let mut background = gpu.computation().unwrap();
    background.after(unpacked);
    background
        .dispatch(&Dispatch {
            pipeline: &invert,
            textures: &[],
            buffers: &[&shared],
            parameters: &[],
            groups: [1, 1, 1],
        })
        .unwrap();
    let inverted = background.submit().unwrap();

    let mut after = gpu.recorder().unwrap();
    after.after(inverted);
    after.fill_from(&result, start(&shared)).unwrap();
    after.submit().unwrap();
    assert_eq!(
        gpu.read_texture(&result).unwrap().bytes,
        [255 - 30, 255 - 20, 255 - 10, 255].repeat(16)
    );
}

/// Подсчёт точек прямо в записи кадра: буфер чистится, шейдер считает, числа приходят потом.
#[test]
fn a_picture_is_counted_without_waiting() {
    const COUNT: &str = "
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bins: array<atomic<u32>, 4>;
@compute @workgroup_size(4, 4) fn main(@builtin(global_invocation_id) id: vec3u) {
    let color = textureLoad(picture, id.xy, 0);
    atomicAdd(&bins[u32(color.r * 3.0 + 0.5)], 1u);
}";
    let gpu = open();
    let size = Size {
        width: 4,
        height: 4,
    };
    // Половина точек чёрная, половина белая.
    let pixels = [[0u8; 8], [255; 8]].concat().repeat(4);
    let picture = gpu
        .upload_texture(Purpose::Source, size, Format::Rgba8, &pixels, 16)
        .unwrap();
    let count = pipeline(&gpu, COUNT);
    let bins = gpu.create_storage(Purpose::Table, 16).unwrap();
    // Второй подсчёт не прибавляется к первому: буфер очищен.
    for _ in 0..2 {
        let mut recorder = gpu.recorder().unwrap();
        recorder.clear_buffer(&bins);
        recorder
            .dispatch(&Dispatch {
                pipeline: &count,
                textures: &[&picture],
                buffers: &[&bins],
                parameters: &[],
                groups: [1, 1, 1],
            })
            .unwrap();
        let numbers = recorder.download(start(&bins), 16).unwrap();
        let submission = recorder.submit().unwrap();
        let deadline = std::time::Instant::now() + WAIT;
        let counted = loop {
            if let Some(bytes) = numbers.read_if_ready(&gpu, submission).unwrap() {
                break bytes.to_vec();
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        };
        let expected: Vec<u8> = [8u32, 0, 0, 8]
            .iter()
            .flat_map(|it| it.to_le_bytes())
            .collect();
        assert_eq!(counted, expected);
    }
}

/// Хвост буфера переезжает в начало; наложение отклоняется.
#[test]
fn part_of_a_buffer_moves_inside_it() {
    let gpu = open();
    let buffer = gpu.create_storage(Purpose::Tensor, 16).unwrap();
    let tail = Slice {
        buffer: &buffer,
        offset: 8,
    };
    let mut computation = gpu.computation().unwrap();
    computation
        .write(start(&buffer), &bytes(&[1.0, 2.0, 3.0, 4.0]))
        .unwrap();
    assert!(computation.copy(tail, start(&buffer), 12).is_err());
    computation.copy(tail, start(&buffer), 8).unwrap();
    let result = computation.download(start(&buffer), 16).unwrap();
    let submission = computation.submit().unwrap();
    assert_eq!(
        numbers(result.read(&gpu, submission, WAIT).unwrap()),
        [3.0, 4.0, 3.0, 4.0]
    );
}

#[test]
fn wrong_inputs_are_refused() {
    let gpu = open();
    let add = pipeline(&gpu, NEIGHBOUR);
    let buffer = gpu.create_storage(Purpose::Tensor, 64).unwrap();
    let other = gpu.create_storage(Purpose::Tensor, 64).unwrap();
    let extra = 0f32.to_le_bytes();
    let mut computation = gpu.computation().unwrap();
    let mut attempt = |buffers: &[&Buffer], parameters: &[u8]| {
        computation.dispatch(&Dispatch {
            pipeline: &add,
            textures: &[],
            buffers,
            parameters,
            groups: [1, 1, 1],
        })
    };
    // Не хватает буфера, не хватает параметров, вход и выход — одно и то же.
    assert!(attempt(&[&buffer], &extra).is_err());
    assert!(attempt(&[&buffer, &other], &[]).is_err());
    assert!(attempt(&[&buffer, &buffer], &extra).is_err());
    // Копирование за край.
    assert!(computation.write(start(&buffer), &[0; 65]).is_err());
    assert!(computation.download(start(&buffer), 65).is_err());
}

#[test]
fn background_lane_does_not_touch_textures() {
    let gpu = open();
    let size = Size {
        width: 4,
        height: 4,
    };
    let picture = gpu
        .upload_texture(Purpose::Source, size, Format::Rgba8, &[0; 64], 16)
        .unwrap();
    let buffer = gpu.create_storage(Purpose::Tensor, 64).unwrap();
    let unpack = pipeline(&gpu, UNPACK);
    let refused = gpu.computation().unwrap().dispatch(&Dispatch {
        pipeline: &unpack,
        textures: &[&picture],
        buffers: &[&buffer],
        parameters: &[],
        groups: [1, 1, 1],
    });
    assert!(refused.is_err());
}

#[test]
fn broken_shader_contract_is_explained() {
    let gpu = open();
    let gap = "
@group(0) @binding(1) var<storage, read_write> result: array<f32>;
@compute @workgroup_size(1) fn main() { result[0] = 1.0; }";
    let error = gpu
        .create_compute_pipeline(&ComputeSpec {
            label: "дыра в номерах",
            wgsl: gap,
            entry: "main",
        })
        .err()
        .unwrap();
    assert!(error.to_string().contains("подряд"), "{error}");
}

/// Память вычислений видна в общем учёте и возвращается, а замер времени работает.
#[test]
fn background_work_is_measured_and_accounted() {
    let gpu = open();
    gpu.set_profiling(true);
    let add = pipeline(&gpu, NEIGHBOUR);
    let first = gpu.create_storage(Purpose::Tensor, 1 << 20).unwrap();
    let second = gpu.create_storage(Purpose::Tensor, 1 << 20).unwrap();
    assert!(gpu.memory().used(Purpose::Tensor) >= 2 << 20);
    let mut computation = gpu.computation().unwrap();
    computation.clear(&first);
    let span = computation.begin_span("сложение");
    computation
        .dispatch(&Dispatch {
            pipeline: &add,
            textures: &[],
            buffers: &[&first, &second],
            parameters: &0f32.to_le_bytes(),
            groups: [(1 << 18) / 16, 1, 1],
        })
        .unwrap();
    computation.end_span(span);
    let submission = computation.submit().unwrap();
    // Запись держит буферы сама: владельцы могут уйти раньше.
    drop((first, second));
    gpu.wait(submission, WAIT).unwrap();
    assert_eq!(gpu.memory().used(Purpose::Tensor), 0);
    let timings = gpu.take_timings();
    assert_eq!(timings[0].submission, submission);
    assert_eq!(timings[0].spans[0].label, "сложение");
    assert!(timings[0].spans[0].milliseconds > 0.0);
}

#[test]
fn absurd_request_is_refused_before_touching_memory() {
    let gpu = open();
    if gpu.memory().allowance.is_none() {
        return;
    }
    assert!(gpu.make_room(1 << 20).is_ok());
    assert!(matches!(
        gpu.make_room(1 << 50),
        Err(GpuError::OutOfMemory(_))
    ));
}

/// Потоки одной группы передают числа по кругу через общий буфер, соседу за две волны от себя. У видеокарты группа лежит
/// на нескольких вычислительных блоках со своими кэшами: без пометки «согласованный» половина прочла бы старое.
const RELAY: &str = "
@group(0) @binding(0) var<storage, read_write> hands: array<u32, 512>;
@compute @workgroup_size(256) fn main(@builtin(local_invocation_id) id: vec3u) {
    hands[id.x] = id.x;
    storageBarrier();
    for (var round = 0u; round < 200u; round++) {
        let own = round % 2u * 256u;
        let next = 256u - own;
        hands[next + id.x] = hands[own + (id.x + 147u) % 256u] + 1u;
        storageBarrier();
    }
}";

#[test]
fn a_wide_group_sees_what_its_threads_wrote() {
    let gpu = open();
    let relay = pipeline(&gpu, RELAY);
    let hands = gpu.create_storage(Purpose::Canvas, 512 * 4).unwrap();
    let mut work = gpu.computation().unwrap();
    work.dispatch(&Dispatch {
        pipeline: &relay,
        textures: &[],
        buffers: &[&hands],
        parameters: &[],
        groups: [1, 1, 1],
    })
    .unwrap();
    let whole = Slice {
        buffer: &hands,
        offset: 0,
    };
    let told = work.download(whole, 256 * 4).unwrap();
    let submission = work.submit().unwrap();
    let told = told.read(&gpu, submission, WAIT).unwrap();
    for (place, four) in told.as_chunks::<4>().0.iter().enumerate() {
        let wanted = (place as u32 + 147 * 200) % 256 + 200;
        assert_eq!(u32::from_le_bytes(*four), wanted, "место {place}");
    }
}
