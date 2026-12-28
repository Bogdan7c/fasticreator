//! Граф с долгим хвостом, а человек нажал Play. Весь прогрев к сроку не успевает: звук обязан быть с первого куска, а хвосты
//! того, что играло раньше, — проступить плавно и потом уже не пропадать.
use super::{
    convoy::{Convoy, Haste, Shipper},
    lateness::impatient,
    montages::{montage, range, track},
    pressure::{BLOCK_FRAMES, Listening, STOCK, steady as clip_at_one_level},
    toil::Toil,
    *,
};
use crate::timeline::{AudioEffect, Timeline};
use gpu::{Draft, Purpose, Readiness};
use sound::Course;
use std::time::Instant;

pub(super) const RATE: i64 = 48_000;
/// Место пуска: задолго до него тон гремел, а сейчас звучит вполголоса. Разница и есть хвост, которого не хватает короткому
/// ходу.
pub(super) const START: i64 = 20 * RATE + 77;
/// Тише этого граф здесь не звучит нигде: ни посреди тона, ни без хвостов.
pub(super) const AUDIBLE: f32 = 0.02;
/// Высота тона. Всё, что слышно, — один гладкий тон, поэтому любой щелчок виден.
const HERTZ: f32 = 220.0;

/// Тон и эхо, которое затихает полтора десятка секунд.
fn ringing() -> (Graph, Score) {
    let nodes = graph(
        vec![built_in("sine"), built_in("delay")],
        vec![link(node(1), 2, "input")],
    );
    let loudness = vec![
        point(at(0, 48_000), 60.0, Course::Step),
        point(at(START - 2 * RATE, 48_000), 60.0, Course::Line),
        point(at(START - RATE, 48_000), 20.0, Course::Step),
    ];
    let score = Score::default()
        .with_knob(NodeKey(1), id("frequency"), HERTZ)
        .with_curve(NodeKey(1), id("level"), loudness)
        .with_knob(NodeKey(2), id("time"), 0.41)
        .with_knob(NodeKey(2), id("feedback"), 78.0);
    (nodes, score)
}

/// Тот же тон в двух огромных залах подряд: граф не только долгий, но и дорогой, и за секунду весь прогрев не пройти.
pub(super) fn in_two_halls() -> (Graph, Score) {
    let nodes = graph(
        vec![built_in("sine"), built_in("reverb"), built_in("reverb")],
        vec![link(node(1), 2, "input"), link(node(2), 3, "input")],
    );
    let (_, mut score) = ringing();
    score.automation.retain(|curve| curve.node == NodeKey(1));
    for hall in [2, 3].map(NodeKey) {
        score = score
            .with_knob(hall, id("decay"), 5.0)
            .with_knob(hall, id("mix"), 60.0);
    }
    (nodes, score)
}

/// Самый большой скачок разности двух звуков от отсчёта к отсчёту.
fn steepest_apart(one: &[f32], other: &[f32]) -> f32 {
    let apart: Vec<f32> = one
        .iter()
        .zip(other)
        .map(|(one, other)| one - other)
        .collect();
    steepest(&apart)
}

/// Короткий ход ведёт с первого куска, точный догоняет и сменяет его. Ни щелчка, ни тишины, а дальше — ровно то, что в файле.
#[test]
fn an_exact_walk_catches_up_and_takes_over_without_a_click() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let (nodes, score) = in_two_halls();
    let mut hurried = settings();
    // Прогрев просит нескольких секунд, а живого блока за секунду дождутся на любой машине.
    hurried.live.start_patience = Duration::from_secs(1);
    hurried.live.warm_up_slice = Duration::from_millis(50);
    hurried.handover = Duration::from_secs(1);
    let show = on_card(&gpu, hurried, &nodes, score.clone());
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(START, SILENCE);
    let report = || show.graph().report();
    let mut told = bench.take(BLOCK_FRAMES, 128, SILENCE);
    assert!(loudest(&told) > AUDIBLE, "{}", loudest(&told));
    assert!(
        report().rough_blocks > 0,
        "проверка не о том: {:?}",
        report()
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while report().exact_returns == 0 {
        assert!(Instant::now() < deadline, "не догнал: {:?}", report());
        told.extend(bench.take(BLOCK_FRAMES, 128, SILENCE));
        // Сколько бы ни считала видеокарта на этой машине, к следующему куску она свободна.
        gpu.wait_idle(Duration::from_secs(20)).unwrap();
    }
    let exact_from = told.len();
    told.extend(bench.take(RATE as usize, 128, SILENCE));
    assert_eq!(report().missed_blocks, 0, "{:?}", report());
    assert_eq!(report().exact_returns, 1, "точный звук остаётся точным");
    assert_eq!(report().handovers, 1, "догнал, а не дожил: {:?}", report());

    let file = on_processor(settings(), &nodes, score);
    let whole = heard(&file, STEREO, START as usize + told.len() / 2, SILENCE);
    let expected = &whole[START as usize * 2..];
    assert_close(
        &told[exact_from..],
        &expected[exact_from..],
        WARMED,
        "дальше как в файле",
    );
    // Сначала хвоста и правда не хватало, а проступил он гладко: круче самого тона разность не идёт нигде.
    let (missing, _) = apart(&told, expected);
    assert!(missing > 0.02, "{missing}");
    let of_a_tone = missing * std::f32::consts::TAU * HERTZ / RATE as f32;
    let worst = steepest_apart(&told, expected);
    assert!(
        worst < of_a_tone * 1.5,
        "щелчок {worst}, у тона {of_a_tone}"
    );
    // Хвосты проступали всю смену, целую секунду, а не разом: в её начале не хватает почти того же, что перед ней.
    let missing_before = |milliseconds: usize| {
        let from = exact_from - milliseconds * 96;
        let tenth = from - 4800..from + 4800;
        let squares = told[tenth.clone()].iter().zip(&expected[tenth]);
        let squares = squares.map(|(told, expected)| (told - expected).powi(2));
        squares.sum::<f32>().sqrt()
    };
    let left = missing_before(900) / missing_before(1100);
    assert!(left > 0.35, "{left}");

    // Догоняя, точный ход снял место пуска: второй раз оно звучит точно сразу.
    let rough = report().rough_blocks;
    bench.begin(START, SILENCE);
    let again = bench.take(BLOCK_FRAMES, 128, SILENCE);
    assert_close(&again, &expected[..again.len()], WARMED, "второй пуск");
    assert_eq!(report().rough_blocks, rough, "{:?}", report());
    assert!(report().snapshots_recalled > 0, "{:?}", report());
    assert_lawful(&gpu);
}

/// Следующий кусок обязан звучать.
fn hear_a_piece(listening: &mut Listening, montage: &Timeline, report: impl Fn() -> GraphReport) {
    let before = listening.told.len();
    listening.hear_one(montage);
    let heard = loudest(&listening.told[before..]);
    assert!(
        heard > AUDIBLE,
        "{heard} перед {}: {:?}",
        listening.next,
        report()
    );
}

/// Видеокарта всё время занята чужой работой, и весь прогрев ей не осилить. Человек слышит звук с первого куска и до конца,
/// поток звука за это не платит, а когда видеокарта освободилась, точный ход догоняет: всё это время он шёл вперёд, а не
/// начинал заново.
#[test]
fn a_busy_card_never_silences_a_long_tail() {
    let gpu = card();
    let (nodes, score) = ringing();
    let toil = Toil::new(&gpu);
    let mut settings = GraphSettings::default();
    // Половина времени остаётся сведению: отладочная сборка медленнее настоящей.
    settings.live.waiting_share = 0.5;
    settings.live.return_after = Duration::from_millis(50);
    let show = on_card(&gpu, settings, &nodes, score);
    let report = || show.graph().report();
    let montage = montage(48_000, Vec::new(), vec![pressure::on_track(0, &show)]);
    let mut listening = Listening::from(START as f64 / RATE as f64);
    listening.mixer.begin_playing(1.0);
    toil.crowd(&gpu, Duration::from_millis(12), || {
        hear_a_piece(&mut listening, &montage, report);
        listening.slowest = Duration::ZERO;
        for _ in 0..200 {
            hear_a_piece(&mut listening, &montage, report);
        }
    });
    assert_eq!(report().missed_blocks, 0, "{:?}", report());
    assert!(
        report().rough_blocks > 0,
        "проверка не о том: {:?}",
        report()
    );
    assert!(listening.slowest < STOCK, "{:?}", listening.slowest);
    gpu.wait_idle(Duration::from_secs(20)).unwrap();
    // Видеокарта свободна: за сколько кусков догонит, зависит от машины, но не «никогда».
    let deadline = Instant::now() + Duration::from_secs(60);
    while report().exact_returns == 0 {
        assert!(Instant::now() < deadline, "не догнал: {:?}", report());
        listening.hear_one(&montage);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(listening.issues, vec![]);
    assert_lawful(&gpu);
}

/// Видеокарта застряла ещё до пуска и не отвечает вовсе. Первый кусок всё равно звучит, и начался звук в срок.
#[test]
fn a_stuck_card_does_not_silence_the_first_piece() {
    let gpu = card();
    let (nodes, score) = ringing();
    let toil = Toil::new(&gpu);
    let show = on_card(&gpu, GraphSettings::default(), &nodes, score);
    let montage = montage(48_000, Vec::new(), vec![pressure::on_track(0, &show)]);
    let mut listening = Listening::from(START as f64 / RATE as f64);
    listening.mixer.begin_playing(1.0);
    let stuck = toil.occupy(&gpu, Duration::from_secs(4));
    listening.hear_one(&montage);
    assert!(!gpu.is_finished(stuck).unwrap(), "проверка опоздала сама");
    assert!(loudest(&listening.told) > AUDIBLE);
    let report = show.graph().report();
    assert_eq!(report.missed_blocks, 0, "{report:?}");
    // Звучит эталон. Точный он или с коротким прогревом, зависит от того, сколько успел процессор.
    assert!(report.reference_blocks > 0, "{report:?}");
    let most = GraphSettings::default().live.start_patience * 3;
    assert!(listening.slowest < most, "{:?}", listening.slowest);
    gpu.wait(stuck, Duration::from_secs(20)).unwrap();
    assert_lawful(&gpu);
}

/// Времени до пуска не дано вовсе, а видеокарта застряла. Первый кусок всё равно считают: до него ждут звук, а не наоборот.
#[test]
fn the_first_piece_is_counted_even_when_the_time_is_up() {
    let gpu = card();
    let (nodes, score) = ringing();
    let toil = Toil::new(&gpu);
    let mut settings = GraphSettings::default();
    settings.live.start_patience = Duration::ZERO;
    let show = on_card(&gpu, settings, &nodes, score);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    let stuck = toil.occupy(&gpu, Duration::from_secs(1));
    bench.begin(START, SILENCE);
    let told = bench.take(BLOCK_FRAMES, 128, SILENCE);
    assert!(!gpu.is_finished(stuck).unwrap(), "проверка опоздала сама");
    assert!(loudest(&told) > AUDIBLE, "{:?}", bench.report());
    assert_eq!(bench.report().missed_blocks, 0, "{:?}", bench.report());
    // Тон начат с середины, и эхо повторяет его начало. Оно плавное: круче самого тона звук не идёт и на повторе.
    let more = bench.take(RATE as usize / 2, 128, SILENCE);
    let of_a_tone = loudest(&more) * std::f32::consts::TAU * HERTZ / RATE as f32;
    let worst = steepest(&more);
    assert!(
        worst < of_a_tone * 1.3,
        "щелчок {worst}, у тона {of_a_tone}"
    );
    gpu.wait(stuck, Duration::from_secs(20)).unwrap();
    assert_lawful(&gpu);
}

/// Человек прыгает по монтажу взад и вперёд, а видеокарта занята. После каждого прыжка звук есть с первого куска, и ни один
/// прыжок не ломает следующий: осев на месте, звук становится точным.
#[test]
fn jumping_back_and_forth_always_sounds_at_once() {
    let gpu = card();
    let (nodes, score) = ringing();
    let toil = Toil::new(&gpu);
    let file = heard(
        &on_processor(settings(), &nodes, score.clone()),
        STEREO,
        START as usize + 60 * RATE as usize,
        SILENCE,
    );
    let mut settings = GraphSettings::default();
    settings.live.waiting_share = 0.5;
    settings.live.start_patience = Duration::from_millis(100);
    let show = on_card(&gpu, settings, &nodes, score);
    let report = || show.graph().report();
    let montage = montage(48_000, Vec::new(), vec![pressure::on_track(0, &show)]);
    let mut listening = Listening::from(0.0);
    toil.crowd(&gpu, Duration::from_millis(6), || {
        for second in [20, 3, 17, 16, 18, 1, 20, 19] {
            listening.next = second * RATE;
            listening.mixer.begin_playing(1.0);
            for _ in 0..12 {
                hear_a_piece(&mut listening, &montage, report);
            }
        }
    });
    assert_eq!(report().missed_blocks, 0, "{:?}", report());
    gpu.wait_idle(Duration::from_secs(20)).unwrap();
    let exact = report().exact_returns;
    let deadline = Instant::now() + Duration::from_secs(60);
    while report().exact_returns == exact {
        assert!(Instant::now() < deadline, "не догнал: {:?}", report());
        listening.hear_one(&montage);
        std::thread::sleep(Duration::from_millis(2));
    }
    // Последний кусок ещё мог застать смену, следующий — уже нет.
    let (from, before) = (listening.next as usize * 2, listening.told.len());
    listening.hear_one(&montage);
    let told = &listening.told[before..];
    assert_close(
        told,
        &file[from..from + told.len()],
        WARMED,
        "осев на месте",
    );
    assert_eq!(listening.issues, vec![]);
    assert_lawful(&gpu);
}

/// Точный ход получает так мало времени, что отстаёт. Звук остаётся коротким, погоня признаёт это сама и больше никому не
/// мешает, а точным звук становится просто со временем.
#[test]
fn a_chase_that_cannot_win_is_given_up() {
    /// Кусок прогрева самый мелкий, а блок большой: за блок на погоню приходится меньше звука, чем играет.
    const BLOCK: u32 = 2048;
    let _punctual = toil::punctual_card();
    let gpu = card();
    let (nodes, score) = in_two_halls();
    let mut hurried = settings();
    hurried.live.start_patience = Duration::from_secs(1);
    hurried.live.warm_up_slice = Duration::from_micros(100);
    hurried.live.block_frames = BLOCK;
    let show = on_card(&gpu, hurried, &nodes, score.clone());
    let report = || show.graph().report();
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(START, SILENCE);
    let mut told = bench.take(BLOCK as usize, BLOCK as usize, SILENCE);
    let deadline = Instant::now() + Duration::from_secs(60);
    while report().exact_returns == 0 {
        assert!(Instant::now() < deadline, "{:?}", report());
        let more = bench.take(BLOCK as usize, BLOCK as usize, SILENCE);
        assert!(loudest(&more) > AUDIBLE, "{:?}", report());
        told.extend(more);
    }
    assert_eq!(report().missed_blocks, 0, "{:?}", report());
    assert!(report().chases_given_up > 0, "{:?}", report());
    let file = on_processor(settings(), &nodes, score);
    let whole = heard(&file, STEREO, START as usize + told.len() / 2, SILENCE);
    let last = told.len() - BLOCK as usize * 2;
    let expected = &whole[START as usize * 2..][last..];
    assert_close(&told[last..], expected, WARMED, "со временем точно");
    assert_lawful(&gpu);
}

/// Видеокарта застряла надолго, а звук ушёл далеко вперёд. Вернувшись, она не проходит всё, что пропустила: хватает
/// последнего прогрева.
#[test]
fn a_card_left_far_behind_does_not_replay_everything() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    let nodes = graph(
        vec![built_in("sine"), built_in("delay")],
        vec![link(node(1), 2, "input")],
    );
    let score = Score::default()
        .with_knob(NodeKey(2), id("time"), 0.05)
        .with_knob(NodeKey(2), id("feedback"), 20.0);
    let show = on_card(&gpu, impatient(), &nodes, score);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(0, SILENCE);
    bench.take(RATE as usize / 10, 128, SILENCE);
    let depth = bench.run.longest_warm_up();
    let stuck = toil.occupy(&gpu, Duration::from_secs(1));
    bench.take(depth as usize * 6, 128, SILENCE);
    assert!(!gpu.is_finished(stuck).unwrap(), "проверка опоздала сама");
    assert!(bench.run.lag().unwrap() > depth, "проверка не о том");
    gpu.wait(stuck, Duration::from_secs(20)).unwrap();
    std::thread::sleep(impatient().live.return_after);
    bench.take(BLOCK_FRAMES, 128, SILENCE);
    let lag = bench.run.lag().unwrap();
    assert!(lag <= depth * 2, "отстала на {lag}, прогрев {depth}");
    assert_lawful(&gpu);
}

/// У узла из папки эталона нет, и подхватить некому. Весь прогрев к сроку не успевает, но короткий ход начинает сразу.
#[test]
fn a_graph_without_a_reference_starts_at_once_too() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let nodes = graph(
        vec![
            built_in("sine"),
            built_in("reverb"),
            built_in("reverb"),
            from_folder("drive"),
        ],
        vec![
            link(node(1), 2, "input"),
            link(node(2), 3, "input"),
            link(node(3), 4, "input"),
        ],
    );
    let (_, score) = in_two_halls();
    let mut hurried = settings();
    hurried.live.start_patience = Duration::from_secs(1);
    hurried.live.warm_up_slice = Duration::from_millis(5);
    let show = on_card(&gpu, hurried, &nodes, score);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(START, SILENCE);
    let told = bench.take(BLOCK_FRAMES, 128, SILENCE);
    let report = show.graph().report();
    assert!(loudest(&told) > AUDIBLE, "{} {report:?}", loudest(&told));
    assert_eq!(report.reference_blocks, 0);
    assert!(report.rough_blocks > 0, "проверка не о том: {report:?}");
    assert_lawful(&gpu);
}

/// Звук, взятый с середины, нарастает, а не обрывается на полуслове. Видеокарта и эталон делают это одинаково, в одном
/// проходе узлы или в разных.
#[test]
fn a_sound_taken_from_the_middle_rises_the_same_everywhere() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let nodes = graph(
        vec![built_in("sine"), built_in("gain"), built_in("sine")],
        vec![link(node(1), 2, "input")],
    );
    // Два генератора: один слышно прямо, другой — через соседа.
    let nodes = Graph {
        nodes: [nodes.nodes, vec![(NodeKey(4), built_in("mixer"))]].concat(),
        links: vec![
            link(node(1), 2, "input"),
            link(node(2), 4, "first"),
            link(node(3), 4, "second"),
        ],
        exit: NodeKey(4),
    };
    let score = Score::default()
        .with_knob(NodeKey(1), id("frequency"), 900.0)
        .with_knob(NodeKey(3), id("frequency"), 1300.0);
    let lonely = graph(vec![built_in("sine")], vec![]);
    let lonely_score = Score::default().with_knob(NodeKey(1), id("frequency"), 900.0);
    for (nodes, score, passes) in [
        (&nodes, &score, sound::Passes::Fused),
        (&nodes, &score, sound::Passes::Separate),
        (&lonely, &lonely_score, sound::Passes::Fused),
    ] {
        let mut settings = settings();
        settings.passes = passes;
        let show = on_card(&gpu, settings, nodes, score.clone());
        let whole = taken_from_the_middle(&gpu, &show, sound::Onset::default());
        let onset = sound::Onset {
            at: START,
            frames: 240,
        };
        let risen = taken_from_the_middle(&gpu, &show, onset);
        assert_close(&risen.0, &risen.1, 2e-6, "карта и эталон");
        for (frame, (risen, whole)) in risen.0.iter().zip(&whole.0).enumerate() {
            let share = ((frame / 2 + 1) as f32 / 240.0).min(1.0);
            let apart = (risen - whole * share).abs();
            assert!(apart < 2e-6, "отсчёт {frame}: {risen} из {whole}");
        }
    }
    assert_lawful(&gpu);
}

/// Три блока подряд от места `START` с чистой памятью: видеокартой и эталоном.
fn taken_from_the_middle(
    gpu: &Gpu,
    show: &TrackGraph,
    onset: sound::Onset,
) -> (Vec<f32>, Vec<f32>) {
    const FRAMES: u32 = 100;
    let graph = show.graph();
    let score = warmth::played(show, STEREO);
    let timing = show.timing(STEREO).unwrap();
    let card = graph.card().unwrap();
    let mut line = line::CardLine::new(graph, card, timing.clone(), 2).unwrap();
    let mut machine = sound::Machine::new(graph.checked().clone(), timing, 2, FRAMES).unwrap();
    let convoy = Convoy::default();
    let patience = Duration::from_secs(20);
    let (mut on_card, mut on_processor) = (Vec::new(), Vec::new());
    for number in 0..3 {
        let block = sound::Block {
            first_frame: START + number * i64::from(FRAMES),
            frames: FRAMES,
            rate: score.rate(),
            layout: sound::Layout::interleaved(2),
            direction: sound::Direction::Forward,
            generation: sound::Generation::default(),
            onset,
        };
        let entry = vec![0.0; block.samples()];
        let cargo = line::Cargo {
            block: &block,
            score: &score,
            entry: &entry,
            patience,
            haste: Haste::Sounding,
            snapshot: None,
        };
        let slot = line.submit(card, &convoy, cargo).unwrap().unwrap();
        let mut told = Vec::new();
        let answer = line.take(card, &convoy, slot, patience, &mut told);
        assert_eq!(answer.unwrap(), line::Answer::Taken);
        on_card.extend(told);
        let mut told = vec![0.0; block.samples()];
        machine.process(&block, &score, &entry, &mut told);
        on_processor.extend(told);
    }
    gpu.wait_idle(patience).unwrap();
    (on_card, on_processor)
}

/// Два долгих эха друг за другом: на дорожке и на клипе под ней. Каждому нужен звук того, кто выше, ещё до места пуска.
/// Первый кусок звучит, а со временем всё становится точным.
#[test]
fn a_chain_of_long_tails_starts_at_once_too() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let echo = |time: f32, prepare: &dyn Fn(&Graph, Score) -> TrackGraph| {
        let nodes = graph(vec![built_in("delay")], vec![link(ENTRY, 1, "input")]);
        let score = Score::default()
            .with_knob(NodeKey(1), id("time"), time)
            .with_knob(NodeKey(1), id("feedback"), 55.0);
        AudioEffect::Graph(prepare(&nodes, score))
    };
    let song = |prepare: &dyn Fn(&Graph, Score) -> TrackGraph| {
        let mut clip = clip_at_one_level(1, 0.0, 5.0);
        clip.effects = vec![echo(0.05, prepare)].into();
        let effects = vec![echo(0.09, prepare), echo(0.07, prepare)];
        montage(48_000, vec![clip], vec![track(0, effects)])
    };
    let mut hurried = settings();
    hurried.live.start_patience = Duration::from_millis(60);
    let shown = song(&|nodes, score| on_card(&gpu, hurried, nodes, score));
    let reference = song(&|nodes, score| on_processor(settings(), nodes, score));
    let mut listening = Listening::from(1.0);
    listening.mixer.begin_playing(1.0);
    listening.hear_one(&shown);
    // Без единого повтора эха, одним прямым звуком сквозь три графа, тон был бы таким тихим.
    let opened = loudest(&listening.told);
    assert!(opened > 0.05, "первый кусок: {opened}");
    listening.hear(&shown, 4.0);
    assert_eq!(listening.issues, vec![]);
    let end = listening.next as f64 / RATE as f64;
    let expected = reference.as_exported(range(1.0, end));
    let last = expected.len() - RATE as usize;
    assert_close(
        &listening.told[last..],
        &expected[last..],
        WARMED,
        "к концу точно",
    );
    assert_lawful(&gpu);
}

/// Прогрев всех графов вместе занимает видеокарту не дольше одного куска, и следующий уходит, когда вернулся прошлый.
#[test]
fn all_warm_ups_together_take_no_more_than_one_slice() {
    const SLICE: Duration = Duration::from_millis(4);
    let gpu = card();
    let store = gpu.create_storage(Purpose::Sound, 64).unwrap();
    let convoy = Convoy::default();
    let shippers = [(); 2].map(|()| Shipper::default());
    let load = |shipper, haste, cost| {
        let mut draft = Draft::default();
        draft.clear(&store);
        let voyage = convoy.load(&gpu, shipper, haste, draft);
        convoy.count_catching_up(cost);
        voyage
    };
    assert_eq!(convoy.room_for_catching_up(SLICE), Ok(SLICE));
    load(&shippers[0], Haste::CatchingUp, SLICE * 3 / 4);
    assert_eq!(convoy.room_for_catching_up(SLICE), Ok(SLICE / 4));
    let shared = load(&shippers[1], Haste::CatchingUp, SLICE);
    assert_eq!(convoy.room_for_catching_up(SLICE), Ok(Duration::ZERO));
    assert_eq!(shared.crew(), 2, "время в пути делят на двоих");
    convoy.unload(&shippers[0]);
    convoy.unload(&shippers[1]);
    assert_eq!(
        convoy.room_for_catching_up(SLICE),
        Ok(SLICE),
        "снятое не в счёт"
    );
    let toil = Toil::new(&gpu);
    let stuck = toil.occupy(&gpu, Duration::from_millis(300));
    load(&shippers[0], Haste::CatchingUp, SLICE / 2);
    convoy.depart();
    assert_eq!(convoy.room_for_catching_up(SLICE), Ok(Duration::ZERO));
    assert!(!gpu.is_finished(stuck).unwrap(), "проверка опоздала сама");
    let answer = convoy.wait_for_catching_up(Duration::from_secs(20));
    assert_eq!(answer, Ok(Readiness::Ready));
    assert_eq!(convoy.room_for_catching_up(SLICE), Ok(SLICE));
    assert_lawful(&gpu);
}
