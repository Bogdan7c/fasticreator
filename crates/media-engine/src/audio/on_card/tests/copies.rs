//! Путь звука по буферам: где он копируется, а где следующий проход читает то самое место, в которое писал прошлый.
use super::*;
use gpu::{Purpose, TransferDirection, TransferReason, TransferReport};
use sound::{
    Arrangement, Block, Direction, Generation, Layout, PlayedScore, Timing, TimingRequest,
};

const BLOCKS: u64 = 8;
const FRAMES: u32 = 256;

fn separate() -> GraphSettings {
    let mut settings = settings();
    settings.passes = sound::Passes::Separate;
    settings.file.block_frames = FRAMES;
    settings
}

/// Что переехало за эти блоки: штуки и байты в каждую сторону.
fn moved(report: &TransferReport) -> [(u64, u64); 3] {
    TransferDirection::ALL.map(|direction| {
        let own = report.of(direction, TransferReason::Resource(Purpose::Sound));
        assert_eq!(
            own,
            report.total(direction),
            "звук едет только под своим именем"
        );
        (own.count, own.bytes)
    })
}

fn cargo<'a>(block: &'a Block, score: &'a PlayedScore, entry: &'a [f32]) -> line::Cargo<'a> {
    line::Cargo {
        block,
        score,
        entry,
        patience: settings().file.patience,
        haste: convoy::Haste::Sounding,
        snapshot: None,
    }
}

/// Прогоняет блоки через конвейер и отвечает, что переехало и сколько памяти звука занято до и после.
fn play(show: &TrackGraph, gpu: &Gpu, wastes_a_copy: bool) -> (TransferReport, [u64; 2]) {
    let (graph, rate) = (show.graph(), SampleRate::new(48_000).unwrap());
    let score = PlayedScore::new(graph.checked(), show.score(), rate, 1e-4);
    let request = TimingRequest {
        rate,
        channels: 2,
        shortest_block: 64,
        quiet: 1e-4,
        peaks: &|key, knob| score.peak(key, knob),
    };
    let timing = Timing::measure(graph.checked(), &request).unwrap();
    let card = graph.card().unwrap();
    let mut line = line::CardLine::new(graph, card, timing, 2).unwrap();
    line.wastes_a_copy = wastes_a_copy;
    let convoy = convoy::Convoy::default();
    let taken = gpu.memory().used(Purpose::Sound);
    let before = gpu.transfers();
    let mut told = Vec::new();
    for number in 0..BLOCKS {
        let block = Block {
            first_frame: number as i64 * i64::from(FRAMES),
            frames: FRAMES,
            rate,
            layout: Layout::new(2, Arrangement::Interleaved).unwrap(),
            direction: Direction::Forward,
            generation: Generation::default(),
            onset: sound::Onset::default(),
        };
        let entry = vec![0.25; block.samples()];
        let cargo = cargo(&block, &score, &entry);
        let slot = line.submit(card, &convoy, cargo).unwrap().unwrap();
        let patience = settings().file.patience;
        let answer = line.take(card, &convoy, slot, patience, &mut told);
        let answer = answer.unwrap();
        assert_eq!(answer, line::Answer::Taken);
        assert!(loudest(&told) > 0.25);
    }
    gpu.wait_idle(settings().file.patience).unwrap();
    let moved = gpu.transfers().since(&before);
    (moved, [taken, gpu.memory().used(Purpose::Sound)])
}

/// Три настоящих прохода подряд. Процессор кладёт вход и таблицу чисел к каждому проходу и забирает ответ, а между
/// проходами звук не едет никуда, и памяти на ходу никто не просит.
#[test]
fn three_passes_hand_the_sound_over_without_a_copy() {
    let gpu = card();
    let show = on_card(&gpu, separate(), &tone_over_entry(), Score::default());
    let (report, [before, after]) = play(&show, &gpu, false);
    let block = u64::from(FRAMES) * 2 * 4;
    let [(told, told_bytes), taken, within] = moved(&report);
    assert_eq!(within, (0, 0), "между проходами копий нет");
    assert_eq!(taken, (BLOCKS, BLOCKS * block), "ответ забирают один раз");
    assert_eq!(told, BLOCKS * 4, "вход и по таблице на проход");
    let tables = told_bytes - BLOCKS * block;
    assert!(tables < BLOCKS * 3 * 1024, "таблицы малы: {tables} байт");
    assert_eq!(before, after, "вся память занята до первого блока");
    assert_lawful(&gpu);
}

/// Та же цепочка с намеренной лишней копией: звук верный, а учёт её показывает. Значит, проверка выше не пустая.
#[test]
fn an_extra_copy_does_not_go_unnoticed() {
    let gpu = card();
    let show = on_card(&gpu, separate(), &tone_over_entry(), Score::default());
    let (report, _) = play(&show, &gpu, true);
    let [_, _, (within, _)] = moved(&report);
    assert_eq!(within, BLOCKS * 3 * 2);
    assert_lawful(&gpu);
}

/// Трасса по местам: каждый проход читает ровно тот диапазон, в который писал прошлый, вход берёт там, куда его
/// положил процессор, а ответ пишет туда, откуда процессор его прочтёт.
#[test]
fn every_pass_reads_the_very_range_the_previous_one_wrote() {
    let gpu = card();
    let show = on_card(&gpu, separate(), &tone_over_entry(), Score::default());
    let route = show.route(STEREO).unwrap();
    let labels: Vec<&str> = route.iter().map(|pass| pass.label.as_str()).collect();
    assert_eq!(labels, ["sine", "gain", "mixer"]);
    assert!(route[0].hears.is_empty(), "генератору вход не нужен");
    assert_eq!(route[1].hears, route[0].tells);
    assert_eq!(route[2].hears[0], route[1].tells[0]);
    assert_eq!(route[2].hears[1].store, Store::HostInput);
    assert_eq!(route[2].tells[0].store, Store::HostOutput);
    let (first, second) = (&route[0].tells[0], &route[1].tells[0]);
    assert_eq!([first.store, second.store], [Store::VideoMemory; 2]);
    assert!(
        first.bytes.end <= second.bytes.start,
        "места не перекрываются"
    );
    let fused = on_card(&gpu, settings(), &tone_over_entry(), Score::default());
    let fused = fused.route(STEREO).unwrap();
    assert_eq!(fused.len(), 1);
    assert_eq!(fused[0].label, "sine + gain + mixer");
}

/// Каналы отдельными кусками: шейдер сам пишет их так, как просит получатель.
#[test]
fn channels_may_be_asked_for_one_after_another() {
    let gpu = card();
    let show = on_card(
        &gpu,
        separate(),
        &graph(vec![built_in("gain")], vec![link(ENTRY, 1, "input")]),
        Score::default(),
    );
    let (graph, rate) = (show.graph(), SampleRate::new(48_000).unwrap());
    let score = PlayedScore::new(graph.checked(), show.score(), rate, 1e-4);
    let request = TimingRequest {
        rate,
        channels: 2,
        shortest_block: 64,
        quiet: 1e-4,
        peaks: &|key, knob| score.peak(key, knob),
    };
    let timing = Timing::measure(graph.checked(), &request).unwrap();
    let card = graph.card().unwrap();
    let mut line = line::CardLine::new(graph, card, timing, 2).unwrap();
    let block = Block {
        first_frame: 0,
        frames: 3,
        rate,
        layout: Layout::new(2, Arrangement::Planar).unwrap(),
        direction: Direction::Forward,
        generation: Generation::default(),
        onset: sound::Onset::default(),
    };
    let entry = [0.1, -0.1, 0.2, -0.2, 0.3, -0.3];
    let (convoy, cargo) = (convoy::Convoy::default(), cargo(&block, &score, &entry));
    let slot = line.submit(card, &convoy, cargo).unwrap().unwrap();
    let mut told = Vec::new();
    let patience = settings().file.patience;
    line.take(card, &convoy, slot, patience, &mut told).unwrap();
    assert_eq!(told, [0.1, 0.2, 0.3, -0.1, -0.2, -0.3]);
    assert_lawful(&gpu);
}
