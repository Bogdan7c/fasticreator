//! Работа к сроку: полоса звука, память, открытая процессору, и учёт каждой копии.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Toil, WAIT, open, pipeline};
use gpu::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Отсчётов в блоке.
const FRAMES: u32 = 256;
const BLOCK: u64 = FRAMES as u64 * 4;

/// Каждый проход читает прошлый: `x * first + second`.
const SCALE: &str = "
@group(0) @binding(0) var<storage, read> source: array<f32>;
@group(0) @binding(1) var<storage, read_write> result: array<f32>;
var<immediate> line: vec2f;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x < arrayLength(&result) {
        result[id.x] = source[id.x] * line.x + line.y;
    }
}";

fn line(slope: f32, shift: f32) -> [u8; 8] {
    let [slope, shift] = [slope, shift].map(f32::to_ne_bytes);
    std::array::from_fn(|index| {
        if index < 4 {
            slope[index]
        } else {
            shift[index - 4]
        }
    })
}

fn to_bytes(samples: &[f32]) -> Vec<u8> {
    let samples = samples.iter();
    samples.flat_map(|sample| sample.to_ne_bytes()).collect()
}

fn start(buffer: &Buffer) -> Slice<'_> {
    Slice { buffer, offset: 0 }
}

fn samples(bytes: &[u8]) -> Vec<f32> {
    let parts = bytes.as_chunks::<4>().0.iter();
    parts.map(|four| f32::from_ne_bytes(*four)).collect()
}

/// Генератор, обработка и сведение: три прохода, а пишет в память процессора последний.
struct Chain {
    pass: ComputePipeline,
    between: [Buffer; 2],
}

impl Chain {
    fn new(gpu: &Gpu) -> Self {
        Self {
            pass: pipeline(gpu, SCALE),
            between: [(); 2].map(|()| gpu.create_storage(Purpose::Sound, BLOCK).unwrap()),
        }
    }

    /// `((x + 1) * 2) - 0.5`.
    fn record(&self, work: &mut Computation, from: &Buffer, to: &Buffer) {
        let [first, second] = &self.between;
        let steps = [
            (from, first, line(1.0, 1.0)),
            (first, second, line(2.0, 0.0)),
            (second, to, line(1.0, -0.5)),
        ];
        for (from, to, parameters) in steps {
            work.dispatch(&Dispatch {
                pipeline: &self.pass,
                textures: &[],
                buffers: &[from, to],
                parameters: &parameters,
                groups: [FRAMES / 64, 1, 1],
            })
            .unwrap();
        }
    }
}

/// Блоки идут по кругу через два места постоянной памяти. Память одна на все блоки, а копий ровно две: процессор
/// положил вход и забрал выход.
#[test]
fn three_passes_reach_the_processor_without_a_copy() {
    let gpu = open();
    const PLACES: u64 = 2;
    let chain = Chain::new(&gpu);
    let input = gpu
        .create_host_input(Purpose::Sound, BLOCK * PLACES)
        .unwrap();
    let output = gpu
        .create_host_output(Purpose::Sound, BLOCK * PLACES)
        .unwrap();
    let taken = gpu.memory().used(Purpose::Sound);
    let before = gpu.transfers();
    const BLOCKS: u64 = 6;
    for block in 0..BLOCKS {
        let place = block % PLACES * BLOCK..(block % PLACES + 1) * BLOCK;
        let played: Vec<f32> = (0..FRAMES)
            .map(|at| (block * 1000) as f32 + at as f32)
            .collect();
        assert_eq!(
            input.write(&gpu, place.start, &to_bytes(&played)).unwrap(),
            HostAccess::Done
        );
        let mut work = gpu.sound_computation().unwrap();
        let from = input.buffer().part(place.clone()).unwrap();
        let to = output.buffer().part(place.clone()).unwrap();
        chain.record(&mut work, &from, &to);
        let submission = work.submit().unwrap();
        assert_eq!(submission.lane(), Lane::Sound);
        assert_eq!(gpu.wait_for(submission, WAIT).unwrap(), Readiness::Ready);
        let mut heard = vec![0; BLOCK as usize];
        assert_eq!(
            output.read_into(&gpu, place.start, &mut heard).unwrap(),
            HostAccess::Done
        );
        let wanted: Vec<f32> = played
            .iter()
            .map(|sample| (sample + 1.0) * 2.0 - 0.5)
            .collect();
        assert_eq!(samples(&heard), wanted, "блок {block}");
    }
    assert_eq!(
        gpu.memory().used(Purpose::Sound),
        taken,
        "память выделена один раз"
    );
    let moved = gpu.transfers().since(&before);
    let sound = TransferReason::Resource(Purpose::Sound);
    let once_a_block = Transferred {
        bytes: BLOCK * BLOCKS,
        count: BLOCKS,
    };
    assert_eq!(
        moved.entries().collect::<Vec<_>>(),
        [
            (TransferDirection::ToCard, sound, once_a_block),
            (TransferDirection::FromCard, sound, once_a_block),
        ]
    );
}

/// Обычный путь делает те же числа с лишней копией на карте, и учёт её показывает.
#[test]
fn an_extra_copy_is_noticed() {
    let gpu = open();
    let chain = Chain::new(&gpu);
    let from = gpu.create_storage(Purpose::Sound, BLOCK).unwrap();
    let to = gpu.create_storage(Purpose::Sound, BLOCK).unwrap();
    let before = gpu.transfers();
    let mut work = gpu.sound_computation().unwrap();
    work.write(start(&from), &to_bytes(&[1.0; FRAMES as usize]))
        .unwrap();
    chain.record(&mut work, &from, &to);
    let told = work.download(start(&to), BLOCK).unwrap();
    // Незаконченная запись ещё ничего не перевезла: видно только то, что процессор уже написал сам.
    let copied = |report: TransferReport| {
        TransferDirection::ALL.map(|direction| report.since(&before).total(direction).count)
    };
    assert_eq!(copied(gpu.transfers()), [1, 0, 0]);
    let submission = work.submit().unwrap();
    let told = told.read(&gpu, submission, WAIT).unwrap();
    assert_eq!(samples(told), [3.5; FRAMES as usize]);
    assert_eq!(copied(gpu.transfers()), [1, 1, 2]);
    assert_eq!(gpu.told_processor(), BLOCK);
}

/// Загрузка картинки и таблиц видна с причиной, а брошенная запись ничего не перевозит.
#[test]
fn transfers_name_their_reasons() {
    let gpu = open();
    let size = Size::new(4, 4);
    gpu.upload_texture(Purpose::Source, size, Format::Rgba8, &[7; 64], 16)
        .unwrap();
    gpu.create_geometry(&[&[1; 12], &[2; 4]]).unwrap();
    let buffer = gpu.create_storage(Purpose::Simulation, 64).unwrap();
    let mut dropped = gpu.computation().unwrap();
    let _never_ready = dropped.download(start(&buffer), 64).unwrap();
    drop(dropped);
    gpu.note_transfer(TransferDirection::FromCard, TransferReason::Codec, 100);
    let once = |bytes| Transferred { bytes, count: 1 };
    let source = TransferReason::Resource(Purpose::Source);
    assert_eq!(
        gpu.transfers().entries().collect::<Vec<_>>(),
        [
            (TransferDirection::ToCard, source, once(64)),
            (
                TransferDirection::ToCard,
                TransferReason::Geometry,
                once(16)
            ),
            (
                TransferDirection::FromCard,
                TransferReason::Codec,
                once(100)
            ),
            (TransferDirection::WithinCard, source, once(64)),
        ]
    );
}

/// Срок вышел: ждущий узнаёт об этом сразу, занятую память испортить не может и дожидается потом.
#[test]
fn a_late_answer_is_not_an_error() {
    let gpu = open();
    let toil = Toil::new(&gpu);
    let chain = Chain::new(&gpu);
    let input = gpu.create_host_input(Purpose::Sound, BLOCK * 2).unwrap();
    let output = gpu.create_host_output(Purpose::Sound, BLOCK).unwrap();
    let ones = to_bytes(&[1.0; FRAMES as usize]);
    assert_eq!(input.write(&gpu, 0, &ones).unwrap(), HostAccess::Done);
    let mut work = gpu.sound_computation().unwrap();
    toil.record(8_000_000, |pass| work.dispatch(pass));
    chain.record(
        &mut work,
        &input.buffer().part(0..BLOCK).unwrap(),
        output.buffer(),
    );
    let submission = work.submit().unwrap();
    let mut heard = vec![0; BLOCK as usize];
    let short = Duration::from_millis(1);
    assert_eq!(gpu.wait_for(submission, short).unwrap(), Readiness::Late);
    assert!(!gpu.is_finished(submission).unwrap());
    let busy = HostAccess::Busy;
    assert_eq!(output.read_into(&gpu, 0, &mut heard).unwrap(), busy);
    assert_eq!(input.write(&gpu, 0, &[0; 4]).unwrap(), busy);
    // Соседнее место свободно: следующий блок готовят, не дожидаясь прошлого.
    assert_eq!(input.write(&gpu, BLOCK, &ones).unwrap(), HostAccess::Done);
    // Обычное ожидание называет опоздание ошибкой, как и раньше.
    assert!(matches!(
        gpu.wait(submission, short),
        Err(GpuError::Timeout { .. })
    ));
    assert_eq!(gpu.wait_for(submission, WAIT).unwrap(), Readiness::Ready);
    assert_eq!(
        output.read_into(&gpu, 0, &mut heard).unwrap(),
        HostAccess::Done
    );
    assert_eq!(samples(&heard), [3.5; FRAMES as usize]);
    // За край не пускают, занято там или нет.
    assert!(input.write(&gpu, BLOCK * 2 - 2, &[0; 4]).is_err());
    assert!(output.read_into(&gpu, 4, &mut heard).is_err());
}

/// Говорит, когда уничтожено.
struct Remains(Arc<AtomicBool>);

impl Drop for Remains {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Тяжёлое чужое освобождение не случается в отправке звука, а звук не ждёт чужих рук.
#[test]
fn sound_and_the_rest_clean_only_after_themselves() {
    let gpu = open();
    let toil = Toil::new(&gpu);
    let finish = |mut work: Computation| {
        // Пустая запись успела бы закончиться ещё внутри своей отправки, и та убрала бы её сама.
        toil.record(1_000_000, |pass| work.dispatch(pass));
        let is_gone = Arc::new(AtomicBool::new(false));
        work.keep(Remains(is_gone.clone()));
        let submission = work.submit().unwrap();
        assert_eq!(gpu.wait_for(submission, WAIT).unwrap(), Readiness::Ready);
        assert!(
            !is_gone.load(Ordering::SeqCst),
            "ожидание к сроку ничего не освобождает"
        );
        is_gone
    };
    let gone = |remains: &AtomicBool| remains.load(Ordering::SeqCst);
    let foreign = finish(gpu.computation().unwrap());
    let own = finish(gpu.sound_computation().unwrap());
    let sound = gpu.sound_computation().unwrap().submit().unwrap();
    assert!(gone(&own), "своё звук убирает сам");
    assert!(!gone(&foreign), "чужое в отправке звука не освобождается");
    gpu.wait(sound, WAIT).unwrap();
    assert!(!gone(&foreign));
    gpu.tidy();
    assert!(gone(&foreign));

    let own = finish(gpu.sound_computation().unwrap());
    gpu.computation().unwrap().submit().unwrap();
    let picture = gpu.recorder().unwrap().submit().unwrap();
    gpu.wait(picture, WAIT).unwrap();
    gpu.collect().unwrap();
    assert!(!gone(&own), "кадр и фон за звуком не убирают");
    gpu.wait_idle(WAIT).unwrap();
    assert!(gone(&own));
}

/// За последним блоком следующей отправки не будет. Его замеры и память отдаёт отдельная уборка звука: она никого не
/// ждёт и чужого не трогает.
#[test]
fn the_last_block_of_sound_is_not_forgotten() {
    let gpu = open();
    let toil = Toil::new(&gpu);
    let feed = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
    let send = |mut work: Computation, rounds: u32| {
        let span = work.begin_span("блок");
        toil.record(rounds, |pass| work.dispatch(pass));
        work.end_span(span);
        let is_gone = Arc::new(AtomicBool::new(false));
        work.keep(Remains(is_gone.clone()));
        (work.submit().unwrap(), is_gone)
    };
    let gone = |remains: &AtomicBool| remains.load(Ordering::SeqCst);

    let (last, own) = send(gpu.sound_computation().unwrap(), 8_000_000);
    gpu.tidy_sound();
    assert!(!gpu.is_finished(last).unwrap(), "уборка звука не ждёт");
    assert!(!gone(&own), "незаконченное не освобождают");
    assert_eq!(gpu.wait_for(last, WAIT).unwrap(), Readiness::Ready);
    gpu.tidy();
    gpu.collect().unwrap();
    assert!(feed.take().timings.is_empty() && !gone(&own));

    let (neighbour, foreign) = send(gpu.computation().unwrap(), 1_000_000);
    assert_eq!(gpu.wait_for(neighbour, WAIT).unwrap(), Readiness::Ready);
    gpu.tidy_sound();
    assert!(gone(&own) && !gone(&foreign));
    let news = feed.take();
    let [timing] = &news.timings[..] else {
        panic!("один замер последнего блока: {news:?}");
    };
    assert_eq!((timing.submission, news.lost), (last, 0));
    assert_eq!(timing.spans.len() + timing.unmeasured as usize, 1);
}

/// Место полосы видно вместе с причиной, если оно не лучшее, и вычисления идут при любом исходе.
#[test]
fn the_seat_of_sound_is_known() {
    let gpu = open();
    let picture = gpu.lane_seat(Lane::Picture);
    assert_eq!(
        (picture.queue, picture.rank, picture.shortfall),
        (QueueShare::Own, QueueRank::Usual, None)
    );
    let sound = gpu.lane_seat(Lane::Sound);
    match (sound.queue, sound.rank) {
        (QueueShare::Own, QueueRank::High) => assert_eq!(sound.shortfall, None),
        (QueueShare::Own, _) => assert_ne!(sound.shortfall, None),
        (QueueShare::SharedWith(neighbour), _) => {
            assert_eq!(
                neighbour,
                Lane::Picture,
                "за долгим расчётом звук опоздал бы"
            );
            assert_eq!(sound.shortfall, Some(SeatShortfall::NoSpareQueue));
        }
    }
    println!("{sound:?}");
}

/// Шейдер видит только своё место: длина списка — длина места, а соседние байты целы.
#[test]
fn a_part_of_a_buffer_is_a_buffer_of_its_own() {
    let gpu = open();
    let pass = pipeline(&gpu, SCALE);
    let step = gpu.part_step().next_multiple_of(BLOCK);
    let ring = gpu.create_storage(Purpose::Sound, step * 3).unwrap();
    let part = |number: u64| ring.part(number * step..number * step + BLOCK).unwrap();
    assert_eq!(part(1).size(), BLOCK);
    assert!(part(1) == part(1) && part(1) != part(2) && part(0) != ring);
    let mut work = gpu.computation().unwrap();
    work.write(
        start(&ring),
        &to_bytes(&vec![9.0; ring.size() as usize / 4]),
    )
    .unwrap();
    work.write(start(&part(1)), &to_bytes(&[2.0; FRAMES as usize]))
        .unwrap();
    // Вход и выход — разные места одной памяти. Групп больше нужного: лишние нити за край места не попадают.
    let mut scale = |from: &Buffer, to: &Buffer| {
        work.dispatch(&Dispatch {
            pipeline: &pass,
            textures: &[],
            buffers: &[from, to],
            parameters: &line(3.0, 1.0),
            groups: [FRAMES / 64 * 2, 1, 1],
        })
    };
    scale(&part(1), &part(2)).unwrap();
    assert!(scale(&part(1), &ring).is_err(), "места перекрываются");
    work.clear(&part(1));
    work.copy(start(&part(2)), start(&part(0)), 8).unwrap();
    let told = work.download(start(&ring), ring.size()).unwrap();
    let submission = work.submit().unwrap();
    let told = samples(told.read(&gpu, submission, WAIT).unwrap());
    let [first, second, third] = [0, 1, 2].map(|number| {
        let from = (number * step / 4) as usize;
        &told[from..from + FRAMES as usize]
    });
    assert_eq!(first[..4], [7.0, 7.0, 9.0, 9.0]);
    assert_eq!(second, [0.0; FRAMES as usize]);
    assert_eq!(third, [7.0; FRAMES as usize]);
    // Место обязано лежать внутри и начинаться по шагу.
    assert!(ring.part(0..ring.size() + 4).is_err());
    assert!(ring.part(2..BLOCK).is_err());
    assert!(ring.part(0..0).is_err());
}

/// Очередь драйвера конечна, и отправка в полную стоит, пока не кончится самая старая работа. Полоса говорит об этом
/// заранее, а место появляется, когда видеокарта догоняет.
#[test]
fn a_crowded_lane_says_so_before_the_driver_makes_the_sender_wait() {
    let gpu = open();
    let toil = Toil::new(&gpu);
    assert!(gpu.has_room(Lane::Sound).unwrap());
    let mut work = gpu.sound_computation().unwrap();
    toil.record(8_000_000, |pass| work.dispatch(pass));
    let first = work.submit().unwrap();
    let mut accepted = 1;
    while gpu.has_room(Lane::Sound).unwrap() {
        gpu.sound_computation().unwrap().submit().unwrap();
        accepted += 1;
        assert!(accepted < 32, "столько amdgpu без ожидания не примет");
    }
    assert!(accepted > 16, "место кончилось слишком рано: {accepted}");
    assert!(!gpu.is_finished(first).unwrap(), "отправка никого не ждала");
    let hurried = gpu.wait_for_room(Lane::Sound, Duration::ZERO).unwrap();
    assert_eq!(hurried, Readiness::Late);
    assert!(gpu.has_room(Lane::Picture).unwrap(), "у кадра своя очередь");
    assert_eq!(
        gpu.wait_for_room(Lane::Sound, WAIT).unwrap(),
        Readiness::Ready
    );
    assert!(gpu.has_room(Lane::Sound).unwrap());
    gpu.wait_idle(WAIT).unwrap();
}
