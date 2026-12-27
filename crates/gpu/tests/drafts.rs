//! Работа разных хозяев в одной записи: каждый получает своё, а отказ одного остаётся у него.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use gpu::*;
use std::time::Duration;

/// Дольше исправная видеокарта ничего из этих проверок не считает, даже если её изображает процессор.
const WAIT: Duration = Duration::from_secs(20);

const NUMBERS: u32 = 64;
const BYTES: u64 = NUMBERS as u64 * 4;

/// Порядок шагов виден в ответе: `x * 3 + shift`.
const STEP: &str = "
@group(0) @binding(0) var<storage, read> source: array<u32>;
@group(0) @binding(1) var<storage, read_write> result: array<u32>;
var<immediate> shift: u32;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
    result[id.x] = source[id.x] * 3u + shift;
}";

fn open() -> Gpu {
    Gpu::headless(Validation::Strict).expect("для проверки нужны Vulkan 1.3 и слой проверки")
}

fn pipeline(gpu: &Gpu) -> ComputePipeline {
    let spec = ComputeSpec {
        label: "шаг",
        wgsl: STEP,
        entry: "main",
    };
    gpu.create_compute_pipeline(&spec).unwrap()
}

struct Owner {
    own: [Buffer; 2],
    told: HostOutput,
}

impl Owner {
    fn new(gpu: &Gpu) -> Self {
        Self {
            own: [(); 2].map(|()| gpu.create_storage(Purpose::Sound, BYTES).unwrap()),
            told: gpu.create_host_output(Purpose::Sound, BYTES).unwrap(),
        }
    }

    /// Туда и обратно через две свои памяти: следующий черновик продолжает с того, на чём кончил прошлый.
    fn there_and_back(&self, step: &ComputePipeline, shift: u32) -> Draft {
        let [first, second] = &self.own;
        let (mut draft, shift) = (Draft::default(), shift.to_ne_bytes());
        for (from, to) in [(first, second), (second, first)] {
            draft.dispatch(&pass(step, &[from, to], &shift)).unwrap();
        }
        draft
    }

    fn heard(&self, gpu: &Gpu) -> u32 {
        let mut bytes = [0; BYTES as usize];
        assert_eq!(
            self.told.read_into(gpu, 0, &mut bytes).unwrap(),
            HostAccess::Done
        );
        let numbers = bytes.as_chunks::<4>().0;
        assert!(numbers.iter().all(|number| *number == numbers[0]));
        u32::from_ne_bytes(numbers[0])
    }
}

fn pass<'a>(
    pipeline: &'a ComputePipeline,
    buffers: &'a [&'a Buffer],
    shift: &'a [u8; 4],
) -> Dispatch<'a> {
    Dispatch {
        pipeline,
        textures: &[],
        buffers,
        parameters: shift,
        groups: [1, 1, 1],
    }
}

/// Память чистят, считают и перекладывают в одной записи десятки хозяев, у каждого по нескольку черновиков. Каждый
/// слышит своё, и порядок внутри хозяина цел, как бы шаги ни перемешались между собой.
#[test]
fn every_owner_gets_its_own_answer_from_a_shared_record() {
    let gpu = open();
    let step = pipeline(&gpu);
    let owners: Vec<Owner> = (0..40).map(|_| Owner::new(&gpu)).collect();
    let shifts = || (1u32..).zip(&owners);
    let cleared = shifts().map(|(shift, owner)| {
        let mut clearing = Draft::default();
        clearing.clear(&owner.own[0]);
        [clearing, owner.there_and_back(&step, shift)]
    });
    let continued = shifts().map(|(shift, owner)| {
        let mut draft = owner.there_and_back(&step, shift);
        let [from, to] =
            [&owner.own[0], owner.told.buffer()].map(|buffer| Slice { buffer, offset: 0 });
        draft.copy(from, to, BYTES).unwrap();
        draft
    });
    let mut work = gpu.sound_computation().unwrap();
    work.add(cleared.flatten().chain(continued));
    let before = gpu.progress(Lane::Sound).unwrap();
    let sent = work.submit().unwrap();
    gpu.wait(sent, WAIT).unwrap();
    let after = gpu.progress(Lane::Sound).unwrap();
    assert_eq!((after.sent - before.sent, after.in_flight()), (1, 0));
    for (shift, owner) in shifts() {
        // Четыре раза подряд «умножить на три и прибавить», начиная с нуля.
        assert_eq!(owner.heard(&gpu), shift * (1 + 3 + 9 + 27));
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Черновик, которому отказали на полпути, бросают вместе с уже добавленным. Соседи его не замечают.
#[test]
fn a_refused_draft_leaves_nothing_behind() {
    let gpu = open();
    let step = pipeline(&gpu);
    let (kept, dropped) = (Owner::new(&gpu), Owner::new(&gpu));
    let tell = |owner: &Owner, shift: u32| {
        let (mut draft, shift) = (Draft::default(), shift.to_ne_bytes());
        draft.clear(&owner.own[0]);
        draft
            .dispatch(&pass(&step, &[&owner.own[0], owner.told.buffer()], &shift))
            .unwrap();
        draft
    };
    let mut work = gpu.sound_computation().unwrap();
    work.add([tell(&kept, 5), tell(&dropped, 6)]);
    gpu.wait(work.submit().unwrap(), WAIT).unwrap();

    let mut refused = tell(&dropped, 7);
    let [first, second] = &dropped.own;
    // Входов меньше, чем ждёт шейдер, а потом вход и выход в одном месте.
    for wrong in [&[first][..], &[first, first]] {
        assert!(refused.dispatch(&pass(&step, wrong, &[0; 4])).is_err());
    }
    let [from, to] = [first, second].map(|buffer| Slice { buffer, offset: 4 });
    assert!(refused.copy(from, to, BYTES).is_err(), "не помещается");
    drop(refused);
    let mut work = gpu.sound_computation().unwrap();
    work.add([tell(&kept, 8)]);
    gpu.wait(work.submit().unwrap(), WAIT).unwrap();
    assert_eq!((kept.heard(&gpu), dropped.heard(&gpu)), (8, 6));
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Одну память в одной ступени читают и шейдер, и копия. Готовой обязаны дождаться оба, а следующая запись — их обоих:
/// пропавшее ожидание в числах видно не всегда, но слой проверки его называет.
#[test]
fn a_shader_and_a_copy_reading_side_by_side_are_both_waited_for() {
    let gpu = open();
    let step = pipeline(&gpu);
    let owner = Owner::new(&gpu);
    let [first, second] = &owner.own;
    let copied = gpu.create_host_output(Purpose::Sound, BYTES).unwrap();
    let mut filled = Draft::default();
    filled.clear(first);
    let shift = 7u32.to_ne_bytes();
    filled
        .dispatch(&pass(&step, &[first, second], &shift))
        .unwrap();
    let mut read = Draft::default();
    read.dispatch(&pass(&step, &[second, owner.told.buffer()], &shift))
        .unwrap();
    let [from, to] = [second, copied.buffer()].map(|buffer| Slice { buffer, offset: 0 });
    read.copy(from, to, BYTES).unwrap();
    let mut wiped = Draft::default();
    wiped.clear(second);
    let mut work = gpu.sound_computation().unwrap();
    work.add([filled, read, wiped]);
    gpu.wait(work.submit().unwrap(), WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
    let mut bytes = [0; BYTES as usize];
    let answer = copied.read_into(&gpu, 0, &mut bytes).unwrap();
    assert_eq!(answer, HostAccess::Done);
    let numbers = bytes.as_chunks::<4>().0;
    assert!(numbers.iter().all(|number| *number == shift));
    assert_eq!(owner.heard(&gpu), 7 * 3 + 7);
}
