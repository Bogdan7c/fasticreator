//! Возвращение на место, которое уже звучало: граф с долгим хвостом продолжает со снимка, и звук точен сразу.
use super::{
    chasing::{AUDIBLE, RATE, START, in_two_halls},
    convoy::{Convoy, Haste, Shipper},
    pressure::BLOCK_FRAMES,
    snapshots::{Delivery, Snapshots},
    *,
};
use gpu::Purpose;
use sound::Course;

/// Тон в зале. До места пуска он гремел: состояние графа там — прежде всего хвост.
fn in_a_hall() -> (Graph, Score) {
    let nodes = graph(
        vec![built_in("sine"), built_in("reverb")],
        vec![link(node(1), 2, "input")],
    );
    let (_, mut score) = in_two_halls();
    score.automation.retain(|curve| curve.node == NodeKey(1));
    let score =
        score
            .with_knob(NodeKey(2), id("decay"), 3.0)
            .with_knob(NodeKey(2), id("mix"), 60.0);
    (nodes, score)
}

/// Прогреться граф успевает всегда, даже на занятой машине. Значит, всякое расхождение с файлом — от чужого состояния.
fn patient() -> GraphSettings {
    let mut settings = settings();
    settings.live.start_patience = Duration::from_secs(10);
    settings.live.warm_up_slice = Duration::from_secs(10);
    settings.live.snapshot_every = Duration::from_millis(500);
    settings
}

/// Прыгает на `place`: с первого куска звук тот же, что в файле. Отвечает, продолжил ли граф со снимка.
fn jump(bench: &mut Bench, place: i64, file: &[f32]) -> bool {
    let recalled = bench.report().snapshots_recalled;
    bench.begin(place, SILENCE);
    let told = bench.take(4 * BLOCK_FRAMES, 128, SILENCE);
    assert!(loudest(&told) > AUDIBLE);
    let expected = &file[place as usize * 2..][..told.len()];
    assert_close(&told, expected, WARMED, &format!("прыжок на {place}"));
    let report = bench.report();
    let of_others = (report.rough_blocks, report.reference_blocks);
    assert_eq!(of_others, (0, 0), "считает видеокарта: {report:?}");
    bench.report().snapshots_recalled > recalled
}

fn file_of(nodes: &Graph, score: Score) -> Vec<f32> {
    let file = on_processor(settings(), nodes, score);
    heard(&file, STEREO, (START + 14 * RATE) as usize, SILENCE)
}

/// Повторное «играть» с того же места, прыжок чуть дальше и петля: граф продолжает со снимка, и звук верен с первого куска.
#[test]
fn a_place_that_was_played_is_continued_and_not_warmed_up() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let (nodes, score) = in_a_hall();
    let file = file_of(&nodes, score.clone());
    let show = on_card(&gpu, patient(), &nodes, score);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(START, SILENCE);
    bench.take_as_played(3 * RATE as usize, SILENCE);
    let report = bench.report();
    assert!(report.snapshots_taken > 3, "{report:?}");
    for place in [START, START + 2 * RATE + 333, START] {
        assert!(jump(&mut bench, place, &file), "{place}");
    }
    assert!(!jump(&mut bench, START - RATE, &file), "здесь ещё не были");
    assert!(jump(&mut bench, START - RATE, &file), "а теперь были");
    assert_lawful(&gpu);
}

/// Память у снимков ограничена. Новые вытесняют давние, но место, откуда пустили звук, остаётся.
#[test]
fn snapshots_keep_to_their_share_of_memory_and_to_the_start() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let (nodes, score) = in_a_hall();
    let file = file_of(&nodes, score.clone());
    let mut settings = patient();
    settings.live.snapshot_mebibytes = 4;
    let show = on_card(&gpu, settings, &nodes, score);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    let before = gpu.memory().used(Purpose::Sound);
    bench.begin(START, SILENCE);
    bench.take_as_played(8 * RATE as usize, SILENCE);
    let taken = gpu.memory().used(Purpose::Sound) - before;
    assert!((1..=4 << 20).contains(&taken), "{taken} байт");
    let report = bench.report();
    assert!(report.snapshots_taken > 10, "{report:?}");
    assert_eq!(report.snapshots_refused, 0);
    assert!(jump(&mut bench, START, &file));
    assert_lawful(&gpu);
}

/// Снимок помнит прежние ручки. Повернули их, пока звук играл или пока стоял, — прежнее состояние не вернётся.
#[test]
fn a_turned_knob_never_brings_the_old_state_back() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let (nodes, score) = in_a_hall();
    let show = on_card(&gpu, patient(), &nodes, score.clone());
    // Громко было только до места пуска: в новом файле от этого остался бы другой хвост.
    let quieter = score.with_curve(
        NodeKey(1),
        id("level"),
        vec![point(at(0, 48_000), 20.0, Course::Step)],
    );
    let turned = TrackGraph::new(show.graph().clone(), quieter.clone()).unwrap();
    let file = file_of(&nodes, quieter);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(START, SILENCE);
    bench.take_as_played(3 * RATE as usize, SILENCE);
    let taken = bench.report().snapshots_taken;
    assert!(taken > 3, "{:?}", bench.report());
    // Ручку повернули на ходу, и звук играет ещё немного.
    bench.run.show(&turned, &mut Vec::new()).unwrap();
    bench.take_as_played(RATE as usize, SILENCE);
    let report = bench.report();
    assert_eq!(report.snapshots_taken, taken, "состояние ещё смешанное");
    assert!(!jump(&mut bench, START + RATE, &file));
    assert!(jump(&mut bench, START + RATE, &file), "место снято заново");
    assert_lawful(&gpu);
}

/// Клип с графом начался в другом месте: до его начала звука нет, и состояние прежнего клипа к нему не относится.
#[test]
fn another_beginning_forgets_the_snapshots() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let (nodes, score) = in_a_hall();
    let show = on_card(&gpu, patient(), &nodes, score);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(START, SILENCE);
    bench.take_as_played(RATE as usize, SILENCE);
    assert!(bench.report().snapshots_taken > 0);
    let begin = |bench: &mut Bench, earliest| {
        bench.run.begin_at(Start {
            from: START,
            ready_from: START,
            needed_from: START,
            heard_from: START,
            earliest,
        });
    };
    begin(&mut bench, START - 100);
    assert_eq!(bench.report().snapshots_recalled, 0);
    begin(&mut bench, 0);
    assert_eq!(bench.report().snapshots_recalled, 0, "забыты насовсем");
    assert_lawful(&gpu);
}

/// Граф, который слышит вход, снимков не делает: клип над ним могли сменить, и состояние было бы от чужого звука. Не делает
/// их и тот, кому велено.
#[test]
fn a_graph_that_hears_its_entry_takes_no_snapshots() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let (nodes, score) = in_a_hall();
    let mut without = patient();
    without.live.snapshot_mebibytes = 0;
    let silenced = on_card(&gpu, without, &nodes, score);
    let hall = graph(vec![built_in("reverb")], vec![link(ENTRY, 1, "input")]);
    let hall_score = Score::default().with_knob(NodeKey(1), id("decay"), 5.0);
    let hearing = on_card(&gpu, patient(), &hall, hall_score);
    for show in [silenced, hearing] {
        let mut bench = Bench::new(&show, STEREO, Urgency::Live);
        bench.begin(START, hiss);
        bench.take_as_played(2 * RATE as usize, hiss);
        assert_eq!(bench.report().snapshots_taken, 0, "{:?}", bench.report());
    }
    assert_lawful(&gpu);
}

/// Снимок делает блок. Блок сняли с погрузки — снимка нет, даже если рейс ушёл с чужими блоками. А пока рейс не ушёл,
/// читать снимок рано.
#[test]
fn a_snapshot_whose_block_never_left_is_not_used() {
    const PLACE: i64 = START + 10;
    let gpu = card();
    let sine = graph(vec![built_in("sine")], vec![]);
    let show = on_card(&gpu, settings(), &sine, Score::default());
    let graph = show.graph();
    let card = graph.card().unwrap();
    let score = warmth::played(&show, STEREO);
    let timing = show.timing(STEREO).unwrap();
    let convoy = Convoy::default();
    let mut live = settings().live;
    live.snapshot_every = Duration::from_millis(100);
    let block = sound::Block {
        first_frame: PLACE,
        frames: 256,
        rate: score.rate(),
        layout: sound::Layout::interleaved(2),
        direction: sound::Direction::Forward,
        generation: sound::Generation::default(),
        onset: sound::Onset::default(),
    };
    let entry = vec![0.0; block.samples()];
    for is_unloaded in [false, true] {
        let mut line = line::CardLine::new(graph, card, timing.clone(), 2).unwrap();
        let state = line.state().clone();
        let mut snapshots = Snapshots::new(&live, state.size(), RATE, 48_000);
        snapshots.begin(PLACE);
        let meter = graph.meter();
        let buffer = snapshots.claim(card, &state, PLACE, meter).unwrap();
        let cargo = line::Cargo {
            block: &block,
            score: &score,
            entry: &entry,
            patience: Duration::ZERO,
            haste: Haste::Sounding,
            snapshot: Some(&buffer),
        };
        let slot = line.submit(card, &convoy, cargo).unwrap().unwrap();
        let (voyage, delivery) = (line.voyage_of(slot), line.snapshot_of(slot));
        snapshots.keep(PLACE, buffer, voyage.unwrap(), delivery.unwrap());
        assert!(snapshots.nearest(0, PLACE).is_none(), "ещё не уехал");
        // Этим же рейсом едет и сосед.
        let mut draft = gpu::Draft::default();
        draft.clear(&gpu.create_storage(Purpose::Sound, 64).unwrap());
        convoy.load(&gpu, &Shipper::default(), Haste::Sounding, draft);
        if is_unloaded {
            line.take_ashore(&convoy);
        }
        convoy.depart();
        let is_there = snapshots.nearest(0, PLACE).is_some();
        assert_eq!(is_there, !is_unloaded);
        assert!(snapshots.nearest(PLACE, PLACE + 1).is_none(), "ход уже там");
        assert!(snapshots.nearest(0, PLACE - 1).is_none(), "снимок дальше");
        gpu.wait_idle(Duration::from_secs(20)).unwrap();
    }
    assert_lawful(&gpu);
}

/// Места всего на один снимок, и с него ещё только начинают. Новый снимок не ложится поверх: ход получил бы чужое состояние.
#[test]
fn a_snapshot_in_use_is_not_overwritten() {
    let gpu = card();
    let sine = graph(vec![built_in("sine")], vec![]);
    let show = on_card(&gpu, settings(), &sine, Score::default());
    let graph = show.graph();
    let (card, meter) = (graph.card().unwrap(), graph.meter());
    let state = gpu.create_storage(Purpose::Sound, 1 << 20).unwrap();
    let mut live = settings().live;
    live.snapshot_mebibytes = 1;
    let mut snapshots = Snapshots::new(&live, state.size(), 60 * RATE, 48_000);
    let convoy = Convoy::default();
    let keep = |snapshots: &mut Snapshots, place| {
        let buffer = snapshots.claim(card, &state, place, meter)?;
        let mut draft = gpu::Draft::default();
        draft.clear(&buffer);
        let voyage = convoy.load(&gpu, &Shipper::default(), Haste::Sounding, draft);
        let raw = buffer.clone();
        snapshots.keep(place, buffer, voyage, Delivery::default());
        Some(raw)
    };
    let first = keep(&mut snapshots, 10 * RATE).unwrap();
    assert!(keep(&mut snapshots, 20 * RATE).is_none(), "ещё не уехал");
    convoy.depart();
    let (_, in_use) = snapshots.nearest(0, 10 * RATE).unwrap();
    let second = keep(&mut snapshots, 20 * RATE).unwrap();
    assert!(second != first, "со снимка ещё начинают");
    convoy.depart();
    drop(in_use);
    let third = keep(&mut snapshots, 30 * RATE).unwrap();
    assert!(third == second, "свободная память идёт в дело");
    convoy.depart();
    gpu.wait_idle(Duration::from_secs(20)).unwrap();
    assert_lawful(&gpu);
}
