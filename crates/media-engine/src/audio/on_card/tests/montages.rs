//! Граф внутри монтажа: плеер и файл слышат одно и то же, а место звука на таймлайне точно до отсчёта.
use super::*;
use crate::{
    audio::{AudioMixer, golden::noise},
    test_support::{audio_clip, seconds, timeline},
    time::{FrameRate, MediaRange, MediaTime},
    timeline::{
        AudioClip, AudioEffect, AudioLayer, AudioTrack, Balance, GainCurve, Material, Timeline,
        VisualStyle,
    },
};
use sound::Course;
use std::sync::Arc;

pub(super) fn track(height: usize, effects: Vec<AudioEffect>) -> AudioTrack {
    AudioTrack {
        id: 70 + height as u64,
        height,
        gain: 1.0,
        balance: Balance::CENTER,
        effects: effects.into(),
        automation: GainCurve::default(),
    }
}

pub(super) fn montage(rate: u32, clips: Vec<AudioClip>, tracks: Vec<AudioTrack>) -> Timeline {
    let mut montage = timeline(Vec::new());
    montage.audio.sample_rate = rate;
    montage.audio_clips = clips;
    montage.audio_tracks = tracks;
    montage
}

fn clip(id: u64, rate: u32, start: f64, end: f64) -> AudioClip {
    audio_clip(id, noise(rate, 1), start, end, 0.5)
}

/// Удары и тон через эхо, поверх — сами клипы дорожки.
fn band(rate: u32) -> (Graph, Score) {
    let nodes = graph(
        vec![
            built_in("impulses"),
            built_in("sine"),
            built_in("mixer"),
            built_in("delay"),
            built_in("soften"),
        ],
        vec![
            link(node(1), 3, "first"),
            link(node(2), 3, "second"),
            link(ENTRY, 3, "third"),
            link(node(3), 4, "input"),
            link(node(4), 5, "input"),
        ],
    );
    let strikes = (0..20).map(|number| {
        // Удары стоят на началах кадров видео 24000/1001.
        let video = sound::VideoRate::new(24_000, 1001).unwrap();
        strike(number, video.start_of(number as i64 * 5), 0.4)
    });
    let score = Score::default()
        .with_strikes(NodeKey(1), strikes.collect())
        .with_curve(
            NodeKey(2),
            id("level"),
            vec![
                point(at(0, rate), 5.0, Course::Line),
                point(at(i64::from(rate), rate), 25.0, Course::Step),
            ],
        )
        .with_knob(NodeKey(4), id("time"), 0.04)
        .with_knob(NodeKey(5), id("reach"), 4.0);
    (nodes, score)
}

pub(super) fn range(start: f64, end: f64) -> MediaRange {
    MediaRange::new(seconds(start), seconds(end))
}

fn length(montage: &Timeline, range: MediaRange) -> usize {
    let rate = montage.audio.sample_rate;
    (range.end.to_samples(rate) - range.start.to_samples(rate)) as usize * 2
}

/// Эталон, видеокарта, плеер и файл на одной партитуре: разница нигде не больше допуска. Файл начинают и с середины:
/// прогрев восстанавливает эхо, которого не слышали.
#[test]
fn the_player_and_the_file_hear_the_same_graph() {
    let _punctual = toil::punctual_card();
    let gpu = card();
    for (rate, video) in [(44_100, (24_000, 1001)), (48_000, (60, 1))] {
        let (nodes, score) = band(rate);
        let with = |show| {
            let clips = vec![clip(1, rate, 0.2, 0.9)];
            let mut montage = montage(rate, clips, vec![track(0, vec![AudioEffect::Graph(show)])]);
            montage.frame_rate = FrameRate {
                numerator: video.0,
                denominator: video.1,
            };
            montage
        };
        let reference = with(on_processor(settings(), &nodes, score.clone()));
        let show = on_card(&gpu, settings(), &nodes, score);
        let carded = with(show.clone());
        let whole = range(0.0, 1.5);
        let expected = reference.as_exported(whole);
        assert!((0.15..1.0).contains(&loudest(&expected)));
        let about = |what: &str| format!("{what}, {rate} Гц");
        assert_close(
            &carded.as_exported(whole),
            &expected,
            AGREEMENT,
            &about("файл"),
        );
        let played = carded.as_played(whole.start, 1.0, expected.len());
        assert_close(&played, &expected, AGREEMENT, &about("плеер"));
        for start in [0.31, 0.95] {
            let late = range(start, 1.5);
            let rest = &expected[expected.len() - length(&carded, late)..];
            assert_close(
                &carded.as_exported(late),
                rest,
                WARMED,
                &about("файл с середины"),
            );
            let played = carded.as_played(late.start, 1.0, rest.len());
            assert_close(&played, rest, WARMED, &about("плеер с середины"));
        }
        assert_only_the_card(&show);
    }
    assert_lawful(&gpu);
}

/// Дорожка без единого клипа: генератор звучит сам. Удар через час от начала стоит на своём отсчёте.
#[test]
fn a_generator_needs_no_clips_and_keeps_its_place_for_hours() {
    let gpu = card();
    for rate in [44_100, 48_000] {
        let struck = 3600 * i64::from(rate) + 12_345;
        let clicks = graph(vec![built_in("impulses")], vec![]);
        let score =
            Score::default().with_strikes(NodeKey(1), vec![strike(1, at(struck, rate), 1.0)]);
        let show = on_card(&gpu, settings(), &clicks, score);
        let montage = montage(
            rate,
            Vec::new(),
            vec![track(2, vec![AudioEffect::Graph(show)])],
        );
        let first = struck - 1000;
        let start = MediaTime::from_samples(first, rate);
        let end = MediaTime::from_samples(first + 3000, rate);
        let exported = montage.as_exported(MediaRange::new(start, end));
        for heard in [montage.as_played(start, 1.0, 6000), exported] {
            let loud = heard
                .iter()
                .enumerate()
                .filter(|(_, sample)| **sample != 0.0);
            let loud: Vec<usize> = loud.map(|(place, _)| place).collect();
            assert_eq!(loud, [2000, 2001], "{rate} Гц");
        }
    }
    assert_lawful(&gpu);
}

/// Клип кончился, а эхо ещё звучит: в файл попадает весь хвост, вплоть до конца диапазона.
#[test]
fn the_tail_goes_on_after_the_clip() {
    let gpu = card();
    let echo = graph(vec![built_in("delay")], vec![link(ENTRY, 1, "input")]);
    let score = Score::default().with_knob(NodeKey(1), id("time"), 0.2);
    let show = on_card(&gpu, settings(), &echo, score);
    let clips = vec![clip(1, 48_000, 0.0, 0.1)];
    let montage = montage(
        48_000,
        clips,
        vec![track(0, vec![AudioEffect::Graph(show)])],
    );
    let heard = montage.as_exported(range(0.0, 1.0));
    let part = |start: f64, end: f64| {
        let place = |at: f64| (at * 48_000.0) as usize * 2;
        loudest(&heard[place(start)..place(end)])
    };
    assert!(part(0.0, 0.1) > 0.1);
    assert_eq!(part(0.105, 0.199), 0.0, "между повторами тихо");
    let repeats = [part(0.2, 0.3), part(0.4, 0.5), part(0.6, 0.7)];
    assert!(repeats[0] > 0.05 && repeats[2] > 0.001, "{repeats:?}");
    // Каждый повтор тише прошлого ровно на ручку: 35 %.
    assert!((repeats[1] / repeats[0] - 0.35).abs() < 1e-3, "{repeats:?}");
    assert!((repeats[2] / repeats[1] - 0.35).abs() < 1e-3, "{repeats:?}");
    assert_lawful(&gpu);
}

/// Граф стоит между фильтрами FFmpeg и ничего не меняет: звук тот же, что без него, до бита. На клипе, на дорожке, на
/// слое и внутри составного клипа.
#[test]
fn a_graph_fits_between_other_effects_everywhere() {
    let gpu = card();
    let nodes = graph(vec![built_in("gain")], vec![link(ENTRY, 1, "input")]);
    let show = on_card(&gpu, settings(), &nodes, Score::default());
    let high = AudioEffect::HighPass {
        frequency_hz: 300.0,
    };
    let low = AudioEffect::LowPass {
        frequency_hz: 4000.0,
    };
    let plain = vec![high.clone(), low.clone()];
    let mixed = vec![high, AudioEffect::Graph(show), low];
    let on_track = |effects| {
        montage(
            48_000,
            vec![clip(1, 48_000, 0.0, 0.6)],
            vec![track(0, effects)],
        )
    };
    let on_clip = |effects: Vec<AudioEffect>| {
        let mut clip = clip(1, 48_000, 0.0, 0.6);
        clip.effects = effects.into();
        montage(48_000, vec![clip], Vec::new())
    };
    let on_layer = |effects: Vec<AudioEffect>| {
        let mut montage = montage(48_000, vec![clip(1, 48_000, 0.0, 0.6)], Vec::new());
        montage.audio_layers = vec![AudioLayer {
            id: 90,
            height: 1,
            range: range(0.1, 0.5),
            style: Arc::new(crate::test_support::FixedStyle(VisualStyle::default(), 1.0)),
            effects: effects.into(),
            fade_in: MediaTime::ZERO,
            fade_out: MediaTime::ZERO,
        }];
        montage
    };
    let nested = |effects| {
        let mut outer = clip(8, 48_000, 0.0, 0.6);
        outer.segment = crate::timeline::MediaSegment::new(
            Material::Montage(Arc::new(on_track(effects))),
            MediaTime::ZERO,
        );
        montage(48_000, vec![outer], Vec::new())
    };
    type Place<'a> = (&'a str, &'a dyn Fn(Vec<AudioEffect>) -> Timeline);
    let places: [Place<'_>; 4] = [
        ("дорожка", &on_track),
        ("клип", &on_clip),
        ("слой", &on_layer),
        ("составной клип", &nested),
    ];
    for (name, place) in places {
        for range in [range(0.0, 0.7), range(0.25, 0.7)] {
            let expected = place(plain.clone()).as_exported(range);
            assert!(loudest(&expected) > 0.05);
            let heard = place(mixed.clone()).as_exported(range);
            // Самые крошечные числа видеокарта вправе считать нулём, остальное обязано сойтись до бита.
            assert_close(&heard, &expected, f32::MIN_POSITIVE, name);
        }
    }
    assert_lawful(&gpu);
}

/// Монтаж с графом, сыгранный назад, — тот же звук с конца: каждый кусок прогревается сам.
#[test]
fn a_graph_played_backward_mirrors_itself() {
    let gpu = card();
    let (nodes, score) = band(48_000);
    let show = on_card(&gpu, settings(), &nodes, score);
    let clips = vec![clip(1, 48_000, 0.2, 0.9)];
    let montage = montage(
        48_000,
        clips,
        vec![track(0, vec![AudioEffect::Graph(show)])],
    );
    let place = range(0.1, 1.3);
    let forward = montage.as_exported(place);
    let mut backward = montage.as_played(place.end, -1.0, forward.len());
    backward.reverse();
    for moment in backward.as_chunks_mut::<2>().0 {
        moment.reverse();
    }
    assert_close(&backward, &forward, WARMED, "назад");
    assert_lawful(&gpu);
}

/// Граф без видеокарты считает процессор, а монтаж без графа не занимает видеокарту вовсе.
#[test]
fn a_montage_without_graphs_never_touches_the_card() {
    let gpu = card();
    let _workshop = SoundWorkshop::on_card(gpu.clone(), settings());
    let before = gpu.transfers();
    let plain = montage(
        48_000,
        vec![clip(1, 48_000, 0.0, 0.5)],
        vec![track(0, Vec::new())],
    );
    assert!(loudest(&plain.as_exported(range(0.0, 0.5))) > 0.1);
    assert!(loudest(&plain.as_played(MediaTime::ZERO, 1.0, 10_000)) > 0.1);
    assert_eq!(gpu.memory().used(gpu::Purpose::Sound), 0);
    assert_eq!(gpu.transfers(), before);
}

/// Граф, который здесь сыграть нельзя: узел работает только на 44,1 кГц, а монтаж идёт на 48. Причина названа, а
/// клип звучит без эффекта.
#[test]
fn a_graph_that_cannot_play_is_reported_and_the_clip_still_sounds() {
    let gpu = card();
    let description = built_in("gain").files().description.replace(
        "on_silence = \"sleeps\"",
        "on_silence = \"sleeps\"\nrates = [44100, 44100]",
    );
    let picky = Node::from_files(NodeFiles::new(&description, built_in("gain").shader())).unwrap();
    let nodes = graph(vec![picky], vec![link(ENTRY, 1, "input")]);
    let show = on_card(&gpu, settings(), &nodes, Score::default());
    let clips = || vec![clip(1, 48_000, 0.0, 0.5)];
    let graphed = montage(
        48_000,
        clips(),
        vec![track(0, vec![AudioEffect::Graph(show)])],
    );
    let plain = montage(48_000, clips(), vec![track(0, Vec::new())]);
    let play = |montage: &Timeline| {
        let mut sound = vec![0.0; 9600];
        let issues = AudioMixer::new().mix(montage, montage.audio, 0, &mut sound);
        (sound, issues)
    };
    let (heard, issues) = play(&graphed);
    assert_eq!(heard, play(&plain).0);
    let [issue] = &issues[..] else {
        panic!("ждали одну причину: {issues:?}");
    };
    assert_eq!(issue.clip, 70);
    let told = issue.error.to_string();
    assert!(told.contains("node 1 does not work at 48000 Hz"), "{told}");
    // На своей частоте тот же граф играет.
    let mut fitting = graphed;
    fitting.audio.sample_rate = 44_100;
    assert_eq!(play(&fitting).1, Vec::new());
    assert_lawful(&gpu);
}
