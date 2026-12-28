use super::*;
use crate::{
    graph::{Graph, Link, Origin, Passage},
    library::built_in_node,
    time::SampleRate,
};

const RATE: u32 = 48_000;
const KEY: NodeKey = NodeKey(1);

fn rate() -> SampleRate {
    SampleRate::new(RATE).unwrap()
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn graph(node: &str) -> crate::graph::CheckedGraph {
    let node = built_in_node(id(node)).unwrap().clone();
    let links = node.inputs().iter().map(|port| Link {
        from: Origin::Entry,
        to: KEY,
        port: port.id,
        passage: Passage::Instant,
    });
    let graph = Graph {
        links: links.collect(),
        nodes: vec![(KEY, node.clone())],
        exit: KEY,
    };
    graph.check().unwrap()
}

fn point(frame: i64, value: f32, course: Course) -> Point {
    Point {
        at: rate().start_of(frame),
        value,
        course,
    }
}

fn played(node: &str, score: &Score) -> PlayedScore {
    PlayedScore::new(&graph(node), score, rate(), 1e-3)
}

/// Значения первой ручки узла на `frames` отсчётах с места `first`, посчитанные блоками по `block`.
fn values(score: &PlayedScore, knob: usize, first: i64, frames: u32, block: u32) -> Vec<f32> {
    let mut values = Vec::new();
    let mut done = 0;
    while done < frames {
        let part = block.min(frames - done);
        let mut segments = Vec::new();
        score.segments((0, knob), first + i64::from(done), part, &mut segments);
        assert!(segments.len() <= part as usize);
        for frame in 0..part as i32 {
            let last = segments.iter().rfind(|segment| segment.begins <= frame);
            values.push(last.unwrap().value_at(frame));
        }
        done += part;
    }
    values
}

fn hits(score: &PlayedScore, first: i64, frames: u32) -> Vec<(i32, f32)> {
    let mut hits = Vec::new();
    score.hits(0, first, frames, (&mut hits, &mut Vec::new()));
    hits.iter().map(|hit| (hit.offset, hit.strength)).collect()
}

/// Скачок на первом отсчёте блока, на последнем и сразу за ним слышен ровно на своём месте.
#[test]
fn a_step_lands_on_its_own_sample_at_any_edge_of_a_block() {
    for frame in [0, 127, 128, 129] {
        let points = vec![
            point(0, 100.0, Course::Step),
            point(frame, 50.0, Course::Step),
        ];
        let score = played(
            "gain",
            &Score::default().with_curve(KEY, id("level"), points),
        );
        for block in [64, 128, 256] {
            let heard = values(&score, 0, 0, 256, block);
            let expected = |at: usize| if at < frame as usize { 1.0 } else { 0.5 };
            for (at, value) in heard.iter().enumerate() {
                assert_eq!(
                    *value,
                    expected(at),
                    "скачок на {frame}, блок {block}, место {at}"
                );
            }
        }
    }
}

#[test]
fn a_line_is_the_same_however_the_sound_is_cut() {
    let points = vec![
        point(37, 0.0, Course::Line),
        point(1003, 100.0, Course::Step),
    ];
    let score = played(
        "gain",
        &Score::default().with_curve(KEY, id("level"), points),
    );
    let whole = values(&score, 0, -20, 1200, 1200);
    for block in [1, 64, 100, 333] {
        assert_eq!(values(&score, 0, -20, 1200, block), whole, "блок {block}");
    }
    assert_eq!((whole[20 + 37], whole[20 + 1003]), (0.0, 1.0));
    assert!((whole[20 + 520] - 0.5).abs() < 1e-6);
    // Середина звучит так же и без начала: прыжок ничего не теряет.
    assert_eq!(values(&score, 0, 500, 100, 64), whole[520..620]);
}

/// Две точки в один момент: линия приходит к первой, дальше звучит вторая.
#[test]
fn points_of_one_moment_keep_the_order_of_the_list() {
    let points = vec![
        point(0, 0.0, Course::Line),
        point(100, 100.0, Course::Step),
        point(100, 20.0, Course::Step),
    ];
    let score = played(
        "gain",
        &Score::default().with_curve(KEY, id("level"), points),
    );
    let heard = values(&score, 0, 98, 3, 3);
    assert!((heard[1] - 0.99).abs() < 1e-6);
    assert_eq!(heard[2], 0.2);
}

/// Очень давняя линия: её начало не помещается в 32 бита от блока.
#[test]
fn a_line_that_began_long_ago_still_leads_to_its_end() {
    let far = 20 * 3600 * i64::from(RATE);
    let points = vec![point(0, 0.0, Course::Line), point(far, 100.0, Course::Step)];
    let score = played(
        "gain",
        &Score::default().with_curve(KEY, id("level"), points),
    );
    let middle = values(&score, 0, far / 4 * 3, 4, 4)[0];
    assert!((middle - 0.75).abs() < 1e-5, "{middle}");
    let end = values(&score, 0, far - 1, 2, 2);
    assert!((end[0] - 1.0).abs() < 1e-5 && end[1] == 1.0, "{end:?}");
}

/// Фаза частоты, которая едет вверх, складывается одинаково при любой нарезке и совпадает с прямой суммой.
#[test]
fn a_gliding_pitch_keeps_its_phase_across_blocks() {
    let points = vec![
        point(100, 200.0, Course::Line),
        point(9000, 3000.0, Course::Step),
    ];
    let score = Score::default().with_curve(KEY, id("frequency"), points);
    let score = played("sine", &score);
    let phases = |block: u32| -> Vec<u32> {
        let mut phases = Vec::new();
        for first in (0..12_000).step_by(block as usize) {
            let mut segments = Vec::new();
            score.segments((0, 0), first, block, &mut segments);
            for frame in 0..block as i32 {
                let last = segments.iter().rfind(|segment| segment.begins <= frame);
                phases.push(last.unwrap().phase_at(frame).0);
            }
        }
        phases
    };
    let whole = phases(12_000);
    let mut turns = 0.0f64;
    let hertz = values(&score, 0, 0, 12_000, 12_000);
    for (at, (phase, hertz)) in whole.iter().zip(&hertz).enumerate() {
        let exact = (turns.rem_euclid(1.0) * 4_294_967_296.0) as u32;
        let apart = phase.wrapping_sub(exact).cast_signed();
        // Десятитысячная доля оборота — тише последнего бита 16-битного звука.
        assert!(apart.unsigned_abs() < 42_949, "отсчёт {at}: {apart}");
        turns += f64::from(*hertz) / f64::from(RATE);
    }
    for block in [64, 240] {
        for (at, (one, other)) in phases(block).iter().zip(&whole).enumerate() {
            let apart = one.wrapping_sub(*other).cast_signed().unsigned_abs();
            assert!(apart < 4000, "блок {block}, отсчёт {at}: {apart}");
        }
    }
}

fn strike(number: u64, frame: i64, strength: f32) -> Strike {
    Strike {
        id: number,
        at: rate().start_of(frame),
        strength,
    }
}

/// Удар на границе блоков звучит один раз: он принадлежит блоку, в котором лежит его отсчёт.
#[test]
fn a_strike_sounds_once_wherever_blocks_meet() {
    let list = vec![strike(1, 0, 0.1), strike(2, 127, 0.2), strike(3, 128, 0.3)];
    let score = played("impulses", &Score::default().with_strikes(KEY, list));
    assert_eq!(hits(&score, 0, 128), [(0, 0.1), (127, 0.2)]);
    assert_eq!(hits(&score, 128, 128), [(0, 0.3)]);
    assert_eq!(hits(&score, 256, 128), []);
}

/// Толпа на одном отсчёте: слышны последние, сколько узел объявил. Остальных нет вовсе, а те, что звучали раньше,
/// вытеснены точно так же, как если бы их вытесняли по одному.
#[test]
fn a_crowd_on_one_sample_leaves_only_the_audible() {
    let node = |reach: &str, most: usize| {
        let files = built_in_node(id("impulses")).unwrap().files().clone();
        let description = files.description.replace("frames = 1", reach);
        let description = description.replace("most = 16", &format!("most = {most}"));
        let files = crate::node::NodeFiles::new(&description, &files.shader);
        crate::node::Node::from_files(files).unwrap()
    };
    let graph = Graph {
        nodes: vec![(KEY, node("frames = 1000", 3))],
        links: vec![],
        exit: KEY,
    };
    let crowd = (0..500).map(|number| strike(number, 100, number as f32));
    let list = [strike(900, 50, 0.5)].into_iter().chain(crowd);
    let score = Score::default().with_strikes(KEY, list.collect());
    let score = PlayedScore::new(&graph.check().unwrap(), &score, rate(), 1e-3);
    let mut heard = Vec::new();
    score.hits(0, 0, 256, (&mut heard, &mut Vec::new()));
    let heard: Vec<_> = heard
        .iter()
        .map(|hit| (hit.offset, hit.until, hit.strength))
        .collect();
    assert_eq!(
        heard,
        [
            (50, 100, 0.5),
            (100, 1100, 497.0),
            (100, 1100, 498.0),
            (100, 1100, 499.0)
        ]
    );
}

#[test]
fn coinciding_strikes_keep_their_order_and_a_repeated_number_is_one_strike() {
    let list = vec![
        strike(9, 10, 0.9),
        strike(4, 10, 0.4),
        strike(9, 50, 0.1),
        strike(5, 20, f32::NAN),
    ];
    let score = played("impulses", &Score::default().with_strikes(KEY, list));
    assert_eq!(hits(&score, 0, 64), [(10, 0.9), (10, 0.4)]);
}

/// Человек поправил монтаж посреди звучания. Удар, который уже прозвучал, второй раз не звучит, даже если его
/// сдвинули вперёд, а громкость доходит до новой без скачка.
#[test]
fn an_edit_takes_over_without_a_jump_or_a_repeat() {
    let before = Score::default().with_knob(KEY, id("level"), 100.0);
    let before = before.with_strikes(KEY, vec![strike(1, 90, 0.5), strike(2, 300, 0.5)]);
    let after = Score::default().with_knob(KEY, id("level"), 0.0);
    let after = after.with_strikes(KEY, vec![strike(1, 150, 0.5), strike(2, 310, 0.5)]);
    let score = played("impulses", &after).after(&played("impulses", &before), 100, 50, 0);
    assert_eq!(hits(&score, 0, 400), [(90, 0.5), (310, 0.5)]);
    let level = values(&score, 0, 0, 200, 64);
    assert_eq!((level[99], level[100], level[150]), (1.0, 1.0, 0.0));
    assert!((level[125] - 0.5).abs() < 1e-6);
    let steepest = level.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    assert!(steepest.fold(0.0, f32::max) < 0.021);
}

/// Другая частота посреди звучания: высота новая, а волна продолжается с того же места.
#[test]
fn a_new_pitch_continues_the_same_wave() {
    let tone = |hertz| Score::default().with_knob(KEY, id("frequency"), hertz);
    let before = played("sine", &tone(440.0));
    let score = played("sine", &tone(997.0)).after(&before, 5000, 0, 4000);
    let phase_at = |score: &PlayedScore, frame: i64| {
        let mut segments = Vec::new();
        score.segments((0, 0), frame, 1, &mut segments);
        segments[0].phase_at(0).0
    };
    let apart = phase_at(&score, 5000).wrapping_sub(phase_at(&before, 5000));
    assert!(apart.cast_signed().abs() < 4096, "{}", apart.cast_signed());
    let step = phase_at(&score, 5001).wrapping_sub(phase_at(&score, 5000));
    let expected = 997.0 / f64::from(RATE) * 4_294_967_296.0;
    assert!((f64::from(step) - expected).abs() < 200.0, "{step}");
}

#[test]
fn a_score_for_another_graph_is_refused() {
    let node = |name| built_in_node(id(name)).unwrap().clone();
    let graph = Graph {
        nodes: vec![(KEY, node("sine"))],
        links: vec![],
        exit: KEY,
    };
    let score = Score::default();
    assert_eq!(score.check(&graph), Ok(()));
    let other = NodeKey(5);
    assert_eq!(
        score
            .clone()
            .with_knob(other, id("level"), 1.0)
            .check(&graph),
        Err(ScoreError::UnknownNode(other))
    );
    let knob = id("feedback");
    assert_eq!(
        score.clone().with_knob(KEY, knob, 1.0).check(&graph),
        Err(ScoreError::UnknownKnob { node: KEY, knob })
    );
    assert_eq!(
        score.with_strikes(KEY, vec![]).check(&graph),
        Err(ScoreError::NoStrikes(KEY))
    );
}
