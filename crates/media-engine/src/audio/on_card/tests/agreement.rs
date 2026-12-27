//! Видеокарта, процессорный эталон и файл отдают один и тот же звук.
use super::*;
use sound::{Course, Length, Passes, VideoRate};

/// Всё, что умеют встроенные узлы, в одном графе: удары, синус с едущей высотой, задержка, сглаживание с
/// заглядыванием вперёд, круг через задержку и вход снаружи.
fn everything() -> Graph {
    let mut whole = graph(
        vec![
            built_in("impulses"),
            built_in("delay"),
            built_in("sine"),
            built_in("gain"),
            built_in("soften"),
            built_in("mixer"),
            built_in("gain"),
            built_in("mixer"),
        ],
        vec![
            link(node(1), 2, "input"),
            link(node(3), 4, "input"),
            link(ENTRY, 5, "input"),
            link(node(2), 6, "first"),
            link(node(4), 6, "second"),
            link(node(5), 6, "third"),
            link(node(6), 7, "input"),
            link(node(7), 8, "first"),
            link(ENTRY, 8, "second"),
        ],
    );
    whole.links.push(Link {
        passage: Passage::Delayed {
            by: Length::Seconds(0.1),
            settles_in: Length::Seconds(0.5),
        },
        ..link(node(8), 6, "fourth")
    });
    whole
}

/// Партитура на том же графе. Точки и удары стоят на первом отсчёте блока, на последнем и сразу за ним, а ещё на
/// началах кадров видео.
fn busy_score(rate: u32, video: VideoRate) -> Score {
    let edges = [0, 255, 256, 257, 4095, 4096, 4097];
    let strikes = (1..).zip(edges).map(|(number, frame)| {
        let strength = 0.1 + number as f32 / 50.0;
        strike(number, at(frame, rate), strength)
    });
    let pictures = (0..20).map(|picture| {
        let value = if picture % 2 == 0 { 80.0 } else { 30.0 };
        point(video.start_of(picture), value, Course::Step)
    });
    Score::default()
        .with_strikes(NodeKey(1), strikes.collect())
        .with_knob(NodeKey(2), id("time"), 0.0125)
        .with_knob(NodeKey(2), id("feedback"), 60.0)
        .with_curve(
            NodeKey(3),
            id("frequency"),
            vec![
                point(at(256, rate), 220.0, Course::Line),
                point(at(4096, rate), 1760.0, Course::Line),
                point(at(9000, rate), 330.0, Course::Step),
            ],
        )
        .with_knob(NodeKey(3), id("voices"), 5.0)
        .with_knob(NodeKey(3), id("spread"), 3.5)
        .with_curve(NodeKey(4), id("level"), pictures.collect())
        .with_knob(NodeKey(5), id("reach"), 9.0)
        .with_knob(NodeKey(6), id("third_level"), 40.0)
        .with_knob(NodeKey(6), id("fourth_level"), 40.0)
        .with_knob(NodeKey(7), id("level"), 70.0)
        .with_knob(NodeKey(8), id("second_level"), 50.0)
}

const PICTURES: [(u32, u32); 2] = [(24_000, 1001), (60, 1)];

/// 44,1 и 48 кГц, блоки 64, 128, 256 и крупные, слитые и раздельные проходы, кадры 24000/1001 и 60 в секунду:
/// видеокарта всегда отвечает то же, что эталон, а длина блока и слияние на ответ не влияют.
#[test]
fn the_card_gives_the_same_sound_as_the_processor() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    const FRAMES: usize = 12_000;
    for (sample_rate, (numerator, denominator)) in [
        (44_100, PICTURES[0]),
        (48_000, PICTURES[0]),
        (48_000, PICTURES[1]),
    ] {
        let format = AudioFormat {
            sample_rate,
            ..STEREO
        };
        let video = VideoRate::new(numerator, denominator).unwrap();
        let score = busy_score(sample_rate, video);
        let reference = on_processor(settings(), &everything(), score.clone());
        let expected = heard(&reference, format, FRAMES, hiss);
        assert!(
            (0.2..1.0).contains(&loudest(&expected)),
            "{}",
            loudest(&expected)
        );
        for (block, passes) in [
            (64, Passes::Fused),
            (128, Passes::Separate),
            (256, Passes::Fused),
            (4096, Passes::Separate),
            (4096, Passes::Fused),
        ] {
            let mut settings = settings();
            settings.file.block_frames = block;
            settings.passes = passes;
            let show = on_card(&gpu, settings, &everything(), score.clone());
            let told = heard(&show, format, FRAMES, hiss);
            let about = format!("{sample_rate} Гц, блок {block}, {passes:?}");
            assert_close(&told, &expected, AGREEMENT, &about);
            assert_only_the_card(&show);
        }
    }
    assert_lawful(&gpu);
}

/// Получатель просит звук кусками любой длины, а вход приходит как придётся: ответ тот же до бита.
#[test]
fn requests_of_any_length_change_nothing() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let score = busy_score(48_000, VideoRate::new(60, 1).unwrap());
    let show = on_card(&gpu, settings(), &everything(), score);
    let whole = heard(&show, STEREO, 9000, hiss);
    for urgency in [Urgency::File, Urgency::Live] {
        let mut bench = Bench::new(&show, STEREO, urgency);
        bench.begin(0, hiss);
        let mut told = Vec::new();
        for (request, portion) in [(1, 1), (517, 128), (64, 4000), (37, 7)]
            .into_iter()
            .cycle()
        {
            if told.len() >= whole.len() {
                break;
            }
            told.extend(bench.take(request, portion, hiss));
        }
        told.truncate(whole.len());
        // Живой звук идёт блоками другой длины: на видеокарте это другие отправки, но не другие числа.
        assert_close(&told, &whole, AGREEMENT, &format!("{urgency:?}"));
    }
    assert_only_the_card(&show);
    assert_lawful(&gpu);
}

/// Импульс стоит точно на своём отсчёте, а на соседних — тишина: на первом отсчёте блока, на последнем и сразу за
/// ним, и через один, и через три прохода.
#[test]
fn an_impulse_lands_on_its_exact_sample() {
    let gpu = card();
    for passes in [Passes::Fused, Passes::Separate] {
        for sample_rate in [44_100, 48_000] {
            let format = AudioFormat {
                sample_rate,
                ..STEREO
            };
            let mut settings = settings();
            settings.file.block_frames = 256;
            settings.passes = passes;
            let places = [0i64, 255, 256, 1023, 1025];
            let strikes = (1..).zip(places);
            let strikes =
                strikes.map(|(number, frame)| strike(number, at(frame, sample_rate), 0.5));
            let clicks = graph(
                vec![built_in("impulses"), built_in("gain"), built_in("mixer")],
                vec![link(node(1), 2, "input"), link(node(2), 3, "first")],
            );
            let score = Score::default().with_strikes(NodeKey(1), strikes.collect());
            let show = on_card(&gpu, settings, &clicks, score);
            let told = heard(&show, format, 2000, SILENCE);
            let (moments, _) = told.as_chunks::<2>();
            for (frame, moment) in moments.iter().enumerate() {
                let is_struck = places.contains(&(frame as i64));
                let expected = if is_struck { [0.25; 2] } else { [0.0; 2] };
                assert_eq!(
                    *moment, expected,
                    "{passes:?}, {sample_rate} Гц, отсчёт {frame}"
                );
            }
        }
    }
    assert_lawful(&gpu);
}

/// Волна не рвётся на стыках блоков и через полминуты стоит в той же фазе, что и по формуле.
#[test]
fn the_phase_of_a_tone_never_breaks_or_drifts() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    let tone = graph(vec![built_in("sine")], vec![]);
    let score = Score::default().with_knob(NodeKey(1), id("frequency"), 997.3);
    let show = on_card(&gpu, settings(), &tone, score);
    let start = 30 * 44_100;
    let format = AudioFormat {
        sample_rate: 44_100,
        ..STEREO
    };
    let mut bench = Bench::new(&show, format, Urgency::Live);
    bench.begin(start, SILENCE);
    let told = bench.take(5000, 100, SILENCE);
    for (index, moment) in told.as_chunks::<2>().0.iter().enumerate() {
        let seconds = (start + index as i64) as f64 / 44_100.0;
        let exact = (seconds * 997.3f64 * std::f64::consts::TAU).sin() * 0.2;
        // Сама ручка хранит 997,3 с точностью `f32`: за полминуты это сотая доля процента оборота.
        assert!(
            (f64::from(moment[0]) - exact).abs() < 2e-3,
            "отсчёт {index}"
        );
    }
    let steepest = 0.2 * std::f32::consts::TAU * 997.3 / 44_100.0;
    let worst = told.windows(3).map(|three| (three[2] - three[0]).abs());
    assert!(worst.fold(0.0, f32::max) <= steepest * 1.001);
    assert_only_the_card(&show);
    assert_lawful(&gpu);
}

/// Щелчок идёт двумя ветвями, и одна из них — узел, который сам опаздывает на сто отсчётов. На выходе обе половины
/// снова в одном отсчёте, том самом, где щёлкнуло.
#[test]
fn a_late_branch_and_a_quick_one_arrive_together() {
    let gpu = card();
    let late = "format_version = 1
id = \"late\"
version = 1
name = \"Late\"
about = \"Answers a hundred samples later and says so\"
kind = \"effect\"
over = \"frames\"
on_silence = \"sleeps\"
latency = { frames = 100 }
warm_up = { frames = 100 }
[[input]]
id = \"input\"
history = 100
";
    let shader =
        "fn sound(frame: u32, channel: u32) -> f32 { return input_at(i32(frame) - 100, channel); }";
    let late = Node::from_files(NodeFiles::new(late, shader)).unwrap();
    let parallel = graph(
        vec![late, built_in("gain"), built_in("mixer")],
        vec![
            link(ENTRY, 1, "input"),
            link(ENTRY, 2, "input"),
            link(node(1), 3, "first"),
            link(node(2), 3, "second"),
        ],
    );
    // Громкость второй ветви меняется ровно на щелчке: автоматика идёт за звуком, а не за местом счёта.
    let level = vec![
        point(at(0, 48_000), 0.0, Course::Step),
        point(at(5000, 48_000), 100.0, Course::Step),
        point(at(5001, 48_000), 0.0, Course::Step),
    ];
    let score = Score::default().with_curve(NodeKey(2), id("level"), level);
    for passes in [Passes::Fused, Passes::Separate] {
        let mut settings = settings();
        settings.passes = passes;
        let show = on_card(&gpu, settings, &parallel, score.clone());
        let click = |frame, _| if frame == 5000 { 0.25 } else { 0.0 };
        let told = heard(&show, STEREO, 6000, click);
        let loud = told
            .iter()
            .enumerate()
            .filter(|(_, sample)| **sample != 0.0);
        let loud: Vec<(usize, f32)> = loud.map(|(place, sample)| (place, *sample)).collect();
        assert_eq!(loud, [(10_000, 0.5), (10_001, 0.5)], "{passes:?}");
    }
    assert_lawful(&gpu);
}

/// Движок и граф считают места одинаково: момент клипа и момент удара, стоящие рядом на таймлайне, попадают в один
/// отсчёт и в один кадр при любой частоте, до нуля и через сутки от начала.
#[test]
fn the_timeline_and_the_graph_share_one_rule_of_time() {
    use crate::time::{FrameRate, MediaTime};
    let day = 24 * 3600 * sound::TICKS_PER_SECOND;
    let moments = (-500i64..500).map(|step| step * (day / 499) + step % 7);
    for ticks in moments.chain(-3..=3) {
        let (ours, graphs) = (MediaTime::from_ticks(ticks), ProjectTime::from_ticks(ticks));
        for hertz in [8_000, 44_100, 48_000, 96_000, 192_000] {
            let rate = SampleRate::new(hertz).unwrap();
            let frame = ours.to_samples(hertz);
            assert_eq!(frame, rate.frame_at(graphs), "{ticks}, {hertz} Гц");
            let start = MediaTime::from_samples(frame, hertz);
            assert_eq!(start.ticks(), rate.start_of(frame).ticks());
        }
        for (numerator, denominator) in [(24_000, 1001), (30_000, 1001), (60, 1), (25, 1)] {
            let video = VideoRate::new(numerator, denominator).unwrap();
            let own = FrameRate {
                numerator,
                denominator,
            };
            // До начала монтажа кадров нет, а удары и ручки бывают.
            if ticks >= 0 {
                let picture = own.frame_index(ours);
                assert_eq!(picture, video.picture_at(graphs), "{ticks}, {numerator}");
                let start = own.frame_start(picture);
                assert_eq!(start.ticks(), video.start_of(picture).ticks());
            }
        }
    }
}
