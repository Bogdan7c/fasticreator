//! Видеокарта занята, пропала или отвечает не вовремя, а человек слушает. Звук не ждёт, не повторяется и не рвётся.
use super::{toil::Toil, *};
use gpu::Purpose;
use sound::Course;
use std::time::Instant;

const PORTION: usize = 512;

/// Настройки, при которых видеокарте дают совсем мало времени.
pub(super) fn impatient() -> GraphSettings {
    let mut settings = settings();
    settings.live.patience = Duration::from_millis(3);
    settings.live.return_after = Duration::from_millis(30);
    settings
}

/// Удары с эхом поверх тона и входа: состояние у графа есть, и потерять его нельзя незаметно.
pub(super) fn echoing() -> (Graph, Score) {
    let nodes = graph(
        vec![
            built_in("impulses"),
            built_in("sine"),
            built_in("mixer"),
            built_in("delay"),
        ],
        vec![
            link(node(1), 3, "first"),
            link(node(2), 3, "second"),
            link(ENTRY, 3, "third"),
            link(node(3), 4, "input"),
        ],
    );
    let strikes = (0..200).map(|number| strike(number, at(number as i64 * 1777, 48_000), 0.6));
    let score = Score::default()
        .with_strikes(NodeKey(1), strikes.collect())
        .with_knob(NodeKey(2), id("frequency"), 313.0)
        .with_knob(NodeKey(4), id("time"), 0.05)
        .with_knob(NodeKey(4), id("feedback"), 50.0);
    (nodes, score)
}

/// Играет кусками, как поток звука, пока `is_enough` не ответит. Возвращает звук и самое долгое ожидание куска.
fn play_until(
    bench: &mut Bench,
    entry: fn(i64, usize) -> f32,
    mut is_enough: impl FnMut(usize) -> bool,
) -> (Vec<f32>, Duration) {
    let (mut told, mut slowest) = (Vec::new(), Duration::ZERO);
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut portions = 0;
    while !is_enough(portions) {
        assert!(
            Instant::now() < deadline,
            "не дождались: {:?}",
            bench.report()
        );
        let began = Instant::now();
        told.extend(bench.take(PORTION, 128, entry));
        slowest = slowest.max(began.elapsed());
        portions += 1;
    }
    (told, slowest)
}

/// Видеокарту заняли на треть секунды прямо во время игры. Звук подхватывает эталон с того же состояния: ни один
/// отсчёт не отличается от верного, ничего не повторяется и никто не ждёт. Потом видеокарта возвращается сама.
#[test]
fn a_busy_card_is_covered_by_the_reference_and_comes_back() {
    let gpu = card();
    let (nodes, score) = echoing();
    let toil = Toil::new(&gpu);
    let show = on_card(&gpu, impatient(), &nodes, score.clone());
    let report = || show.graph().report();
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(0, hiss);
    let (mut told, _) = play_until(&mut bench, hiss, |portions| portions == 10);
    let busy = Duration::from_millis(300);
    let stuck = toil.occupy(&gpu, busy);
    let (more, slowest) = play_until(&mut bench, hiss, |_| report().reference_blocks >= 20);
    told.extend(more);
    assert!(slowest < busy / 2, "кусок ждал {slowest:?}");
    let covered = report();
    assert!(
        covered.late_blocks > 0 && covered.missed_blocks == 0,
        "{covered:?}"
    );
    gpu.wait(stuck, Duration::from_secs(20)).unwrap();
    std::thread::sleep(Duration::from_millis(40));
    let before = covered.card_blocks;
    let (more, _) = play_until(&mut bench, hiss, |_| {
        std::thread::sleep(Duration::from_millis(1));
        report().card_blocks >= before + 10
    });
    told.extend(more);
    assert!(!report().is_card_gone);

    let expected = on_processor(settings(), &nodes, score);
    let expected = heard(&expected, STEREO, told.len() / 2, hiss);
    assert_close(&told, &expected, WARMED, "звук с перебоем");
    assert_lawful(&gpu);
}

/// Догоняя, видеокарта занимает все места графа, и живому блоку сразу деться некуда. Это не опоздание: доделает — и
/// продолжит с того же отсчёта. Начинай она каждый раз сначала, она не вернулась бы никогда.
#[test]
fn catching_up_through_every_slot_still_brings_the_card_back() {
    const RETURN_AFTER: Duration = Duration::from_secs(2);
    /// Играет не быстрее, чем слышит человек: иначе догонять пришлось бы убегающий звук.
    const LENGTH_OF_PORTION: Duration = Duration::from_millis(10);
    let gpu = card();
    let toil = Toil::new(&gpu);
    let nodes = graph(vec![built_in("delay")], vec![link(ENTRY, 1, "input")]);
    let score = Score::default()
        .with_knob(NodeKey(1), id("time"), 0.05)
        .with_knob(NodeKey(1), id("feedback"), 20.0);
    let mut settings = impatient();
    settings.live.return_after = RETURN_AFTER;
    let remembered = {
        let show = on_card(&gpu, settings, &nodes, score.clone());
        Bench::new(&show, STEREO, Urgency::Live)
            .run
            .longest_warm_up()
    };
    // Пропущенное делится ровно на столько кусков, сколько у графа мест.
    settings.file.block_frames = (remembered as u32).div_ceil(settings.slots() as u32);
    assert_eq!(settings.within_reason(), settings);
    let show = on_card(&gpu, settings, &nodes, score);
    let report = || show.graph().report();
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(0, hiss);
    play_until(&mut bench, hiss, |portions| portions == 10);
    // Очередь занята и тогда, когда граф опоздал, и тогда, когда пришла пора возвращаться.
    let began = Instant::now();
    toil.crowd(&gpu, Duration::from_millis(100), || {
        play_until(&mut bench, hiss, |_| {
            std::thread::sleep(LENGTH_OF_PORTION);
            began.elapsed() > RETURN_AFTER + Duration::from_millis(500)
        });
    });
    let (before, freed) = (report(), Instant::now());
    assert!(
        before.reference_blocks > 0 && before.late_blocks > 0,
        "{before:?}"
    );
    play_until(&mut bench, hiss, |_| {
        std::thread::sleep(LENGTH_OF_PORTION);
        report().card_blocks >= before.card_blocks + 10
    });
    assert!(freed.elapsed() < RETURN_AFTER / 2, "{:?}", freed.elapsed());
    assert_lawful(&gpu);
}

/// Видеокарта всё время отвечает, но втрое медленнее, чем играет звук: перед каждым блоком стоит чужая работа.
/// Готовить звук медленнее, чем он играет, поток из-за этого не начинает: все ожидания вместе ограничены.
#[test]
fn a_card_that_never_keeps_up_does_not_eat_the_stock_of_the_player() {
    let gpu = card();
    let (nodes, score) = echoing();
    let toil = Toil::new(&gpu);
    // Сроки обычные, те, с которыми граф играет у человека.
    let pace = GraphSettings::default().live;
    let mut settings = settings();
    settings.live = pace;
    let show = on_card(&gpu, settings, &nodes, score);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(0, hiss);
    // Опыт начинается с карты, которая успевает: соседние проверки могли занять её ещё на старте.
    play_until(&mut bench, hiss, |_| {
        std::thread::sleep(Duration::from_millis(1));
        show.graph().report().card_blocks >= 10
    });
    let before = show.graph().report();
    let sounded = Duration::from_secs(1);
    toil.crowd(&gpu, Duration::from_millis(16), || {
        bench.take_as_played(48_000, hiss);
    });
    let after = show.graph().report();
    assert!(after.late_blocks > before.late_blocks, "{after:?}");
    let waited = after.waited - before.waited;
    // Каждое ожидание может проспать свой срок на миллисекунду-другую: система будит не мгновенно.
    let most = pace.patience + sounded.mul_f32(pace.waiting_share) + Duration::from_millis(50);
    assert!(
        waited < most,
        "ждали {waited:?} на {sounded:?} звука, можно {most:?}"
    );
    assert_lawful(&gpu);
}

/// У узла из папки эталона нет. Опоздание — это тишина с плавным спадом, а не щелчок и не повтор старого блока, и
/// она посчитана.
#[test]
fn without_a_reference_a_late_block_fades_and_is_counted() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    let nodes = graph(
        vec![built_in("sine"), from_folder("drive")],
        vec![link(node(1), 2, "input")],
    );
    let score = Score::default().with_knob(NodeKey(1), id("frequency"), 100.0);
    let show = on_card(&gpu, impatient(), &nodes, score);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(0, SILENCE);
    let (mut told, _) = play_until(&mut bench, SILENCE, |portions| portions == 10);
    let stuck = toil.occupy(&gpu, Duration::from_millis(300));
    let report = || show.graph().report();
    let (more, _) = play_until(&mut bench, SILENCE, |_| report().missed_blocks >= 20);
    told.extend(more);
    assert_eq!(report().reference_blocks, 0);
    gpu.wait(stuck, Duration::from_secs(20)).unwrap();
    std::thread::sleep(Duration::from_millis(40));
    let before = report().card_blocks;
    let (more, _) = play_until(&mut bench, SILENCE, |_| {
        std::thread::sleep(Duration::from_millis(1));
        report().card_blocks >= before + 10
    });
    told.extend(more);
    let (left, _) = told.as_chunks::<2>();
    let quiet = left.iter().filter(|moment| moment[0] == 0.0).count();
    assert!(quiet > 256, "пропуск — тишина, а не прошлый блок: {quiet}");
    let end = &told[told.len() - 1000..];
    assert!(loudest(end) > 0.05, "звук вернулся");
    // Самый крутой честный наклон у тона 100 Гц здесь меньше 0,003 за отсчёт, а спад за 5 мс добавляет ещё столько же.
    let worst = steepest(&told);
    assert!(worst < 0.01, "щелчок {worst}");
    assert_lawful(&gpu);
}

/// Политика «без обработки»: пока видеокарты нет, слышен сам клип, на своём месте.
#[test]
fn the_unprocessed_sound_may_stand_in_for_a_late_effect() {
    let gpu = card();
    let mut settings = impatient();
    settings.late = LatePolicy::Unprocessed;
    let nodes = graph(vec![from_folder("drive")], vec![link(ENTRY, 1, "input")]);
    let show = on_card(&gpu, settings, &nodes, Score::default());
    let toil = Toil::new(&gpu);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    let steady = |_, _| 0.3;
    bench.begin(0, steady);
    play_until(&mut bench, steady, |portions| portions == 10);
    let stuck = toil.occupy(&gpu, Duration::from_millis(300));
    let missed = || show.graph().report().missed_blocks;
    let (told, _) = play_until(&mut bench, steady, |_| missed() >= 20);
    assert!(
        told[told.len() - 1000..]
            .iter()
            .all(|sample| *sample == 0.3)
    );
    gpu.wait(stuck, Duration::from_secs(20)).unwrap();
    assert_lawful(&gpu);
}

/// Видеокарта пропала насовсем. С эталоном звук продолжается тем же самым, без него граф честно отказывает, а
/// причина названа один раз.
#[test]
fn a_lost_card_does_not_stop_the_sound() {
    let gpu = card();
    let (nodes, score) = echoing();
    let show = on_card(&gpu, settings(), &nodes, score.clone());
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(0, hiss);
    let mut told = bench.take(5000, 128, hiss);
    bench.run.lose_card();
    told.extend(bench.take(5000, 128, hiss));
    let expected = on_processor(settings(), &nodes, score);
    assert_close(
        &told,
        &heard(&expected, STEREO, 10_000, hiss),
        WARMED,
        "без карты",
    );
    assert!(show.graph().report().is_card_gone);
    assert!(matches!(
        bench.run.take_complaint(),
        Some(GraphFailure::Card(_))
    ));
    bench.take(5000, 128, hiss);
    assert_eq!(bench.run.take_complaint(), None);

    // Эталона нет: звук плавно стихает, как велят настройки, а не обрывается и не идёт мимо эффекта.
    let foreign = graph(vec![from_folder("drive")], vec![link(ENTRY, 1, "input")]);
    let show = on_card(&gpu, settings(), &foreign, Score::default());
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    let steady = |_, _| 0.3;
    bench.begin(0, steady);
    let mut told = bench.take(5000, 128, steady);
    bench.run.lose_card();
    told.extend(bench.take(5000, 128, steady));
    assert!(loudest(&told[..5000]) > 0.1);
    assert_eq!(loudest(&told[told.len() - 2000..]), 0.0);
    assert!(
        steepest(&told[1000..]) < 0.01,
        "{}",
        steepest(&told[1000..])
    );
    assert!(show.graph().report().missed_blocks > 0);
    assert!(matches!(
        bench.run.take_complaint(),
        Some(GraphFailure::Card(_))
    ));
    bench.take(5000, 128, steady);
    assert_eq!(bench.run.take_complaint(), None);
    assert_lawful(&gpu);
}

/// Пуск, а видеокарта ещё занята. Звука никто пока не слышит, поэтому её дожидаются, а не зовут эталон.
#[test]
fn before_the_start_the_card_is_waited_for() {
    let gpu = card();
    let (nodes, score) = echoing();
    let toil = Toil::new(&gpu);
    let mut settings = impatient();
    settings.live.start_patience = Duration::from_secs(10);
    let show = on_card(&gpu, settings, &nodes, score);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    toil.occupy(&gpu, Duration::from_millis(200));
    bench.begin(0, hiss);
    bench.take(PORTION, 128, hiss);
    let report = show.graph().report();
    assert!(report.waited > Duration::from_millis(50), "{report:?}");
    assert_only_the_card(&show);
    assert_lawful(&gpu);
}

/// Для файла опоздание — ошибка: ни тишины вместо звука, ни пропуска он не получит.
#[test]
fn a_file_never_gets_a_hole_instead_of_a_late_block() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    let mut settings = settings();
    settings.file.patience = Duration::from_millis(100);
    let (nodes, score) = echoing();
    let show = on_card(&gpu, settings, &nodes, score);
    let mut run = GraphRun::new(&show, STEREO, &listener(Urgency::File)).unwrap();
    run.begin(0, 0);
    let stuck = toil.occupy(&gpu, Duration::from_millis(1000));
    let refusal = run.process(&vec![0.0; 2 * 4096 * 4], &mut Vec::new());
    assert_eq!(refusal, Err(GraphFailure::FileLate));
    assert_eq!(show.graph().report().missed_blocks, 0);
    gpu.wait(stuck, Duration::from_secs(20)).unwrap();
    assert_lawful(&gpu);
}

/// Прыжок, пока блоки в пути. Старых блоков никто не слышит: с нового места звучит то же, что при сплошной игре.
#[test]
fn a_jump_leaves_the_blocks_in_flight_behind() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let (nodes, score) = echoing();
    let show = on_card(&gpu, settings(), &nodes, score);
    let whole = heard(&show, STEREO, 60_000, hiss);
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(0, hiss);
    bench.take(1000, 128, hiss);
    for start in [40_001i64, 5, 33_333, 40_001] {
        // Ещё блоки в пути, и очередь занята прошлым местом.
        let stale = show.graph().report().stale_blocks;
        bench.begin(start, hiss);
        assert!(show.graph().report().stale_blocks > stale);
        let told = bench.take(2000, 100, hiss);
        let from = start as usize * 2;
        assert_close(
            &told,
            &whole[from..from + 4000],
            WARMED,
            &format!("с отсчёта {start}"),
        );
    }
    assert_only_the_card(&show);
    assert_lawful(&gpu);
}

/// Петля: одно и то же место звучит одинаково до бита, сколько бы раз его ни играли и что бы ни звучало до него.
/// Прошлый круг писал эхо в те же места памяти, и во втором его быть не должно.
#[test]
fn a_loop_repeats_itself_exactly() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let (nodes, score) = echoing();
    let show = on_card(&gpu, settings(), &nodes, score);
    let turn = |bench: &mut Bench| {
        bench.begin(40_000, hiss);
        bench.take(6000, 128, hiss)
    };
    let untouched = turn(&mut Bench::new(&show, STEREO, Urgency::Live));
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    let warmed_from = 40_000 - bench.run.longest_warm_up();
    assert!((2_400..20_000).contains(&warmed_from), "{warmed_from}");
    bench.begin(0, hiss);
    bench.take(20_000, 128, hiss);
    for _ in 0..3 {
        assert_close(&turn(&mut bench), &untouched, 0.0, "круг");
    }
    assert_only_the_card(&show);
    assert_lawful(&gpu);
}

/// Ручку повернули посреди игры: громкость доходит до новой без скачка, эхо не обрывается, память видеокарты
/// остаётся той же.
#[test]
fn a_turned_knob_glides_and_the_echo_lives_on() {
    let gpu = card();
    let nodes = graph(
        vec![built_in("gain"), built_in("delay")],
        vec![link(ENTRY, 1, "input"), link(node(1), 2, "input")],
    );
    let workshop = SoundWorkshop::on_card(gpu.clone(), settings());
    let prepared = workshop.prepare(&nodes).unwrap();
    let level = |level: f32| {
        let score = Score::default()
            .with_knob(NodeKey(1), id("level"), level)
            .with_knob(NodeKey(2), id("time"), 0.1);
        TrackGraph::new(prepared.clone(), score).unwrap()
    };
    let mut bench = Bench::new(&level(100.0), STEREO, Urgency::Live);
    let steady = |_, _| 0.5;
    bench.begin(0, steady);
    // Эхо самого начала успевает отзвучать: дальше ступенек в звуке нет.
    let turned = 60_000;
    bench.take(turned, 128, steady);
    let taken = gpu.memory().used(Purpose::Sound);
    bench.show(&level(0.0));
    let turned_at = bench.fed as usize;
    let told = bench.take(15_000, 128, steady);
    assert_eq!(gpu.memory().used(Purpose::Sound), taken);
    let left: Vec<f32> = told.iter().step_by(2).copied().collect();
    let steepest = left.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    assert!(steepest.fold(0.0, f32::max) < 0.5 / 200.0, "скачка нет");
    // Своего звука уже нет, а повтор прежнего ещё слышен.
    let after = turned_at + 500 - turned;
    assert!(left[after] > 0.1, "эхо оборвалось: {}", left[after]);
    assert!(loudest(&left[14_000..]) < 0.1);
    assert_lawful(&gpu);
}

/// На входе давно тишина: видеокарту не зовут, а первый же звук после сна обработан целиком.
#[test]
fn a_graph_sleeps_through_silence_and_wakes_up_clean() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let nodes = graph(vec![built_in("delay")], vec![link(ENTRY, 1, "input")]);
    let score = Score::default().with_knob(NodeKey(1), id("time"), 0.01);
    let show = on_card(&gpu, settings(), &nodes, score.clone());
    let click = |frame: i64, _| {
        if frame == 10 || frame == 60_000 {
            0.5
        } else {
            0.0
        }
    };
    let mut bench = Bench::new(&show, STEREO, Urgency::Live);
    bench.begin(0, click);
    let mut told = bench.take(40_000, 128, click);
    let blocks = show.graph().report().card_blocks;
    told.extend(bench.take(15_000, 128, click));
    assert_eq!(
        show.graph().report().card_blocks,
        blocks,
        "спящий граф видеокарту не занимает"
    );
    told.extend(bench.take(20_000, 128, click));
    let expected = on_processor(settings(), &nodes, score);
    let expected = heard(&expected, STEREO, 75_000, click);
    assert_close(&told, &expected, WARMED, "со сном");
    assert!(told[60_000 * 2] > 0.2);
    assert_only_the_card(&show);
    assert_lawful(&gpu);
}

/// Обратная связь длиннее блока и частые точки автоматики: блоки делятся сами, звук от этого не меняется.
#[test]
fn a_crowded_score_splits_the_blocks_and_not_the_sound() {
    let gpu = card();
    let nodes = graph(vec![built_in("gain")], vec![link(ENTRY, 1, "input")]);
    let points = (0..6000).map(|frame| {
        let value = if frame % 2 == 0 { 100.0 } else { 50.0 };
        point(at(frame, 48_000), value, Course::Step)
    });
    let score = Score::default().with_curve(NodeKey(1), id("level"), points.collect());
    let show = on_card(&gpu, settings(), &nodes, score);
    let told = heard(&show, STEREO, 6000, |_, _| 0.5);
    for (frame, moment) in told.as_chunks::<2>().0.iter().enumerate() {
        let expected = if frame % 2 == 0 { 0.5 } else { 0.25 };
        assert_eq!(*moment, [expected; 2], "отсчёт {frame}");
    }
    assert_lawful(&gpu);
}
