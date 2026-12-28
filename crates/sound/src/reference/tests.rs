use super::*;
use crate::{
    block::{Arrangement, Direction, Generation, Layout},
    graph::{Graph, Link, Origin, Passage},
    library::built_in_node,
    node::{Length, NodeFiles},
    score::{Course, Point, Score, Strike},
    time::{SampleRate, VideoRate},
    timing::TimingRequest,
};
use property::Id;

const QUIET: f32 = 1e-4;
const LONGEST: u32 = 512;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn node(key: u32, name: &str) -> (NodeKey, Node) {
    (NodeKey(key), built_in_node(id(name)).unwrap().clone())
}

fn link(from: Origin, to: u32, port: &str) -> Link {
    Link {
        from,
        to: NodeKey(to),
        port: id(port),
        passage: Passage::Instant,
    }
}

const fn of(key: u32) -> Origin {
    Origin::Node(NodeKey(key))
}

fn strike(number: u64, rate: SampleRate, frame: i64) -> Strike {
    Strike {
        id: number,
        at: rate.start_of(frame),
        strength: 1.0,
    }
}

/// Граф с партитурой, готовый звучать.
struct Player {
    machine: Machine,
    score: PlayedScore,
    rate: SampleRate,
    onset: crate::Onset,
}

impl Player {
    fn new(graph: &Graph, score: &Score, hertz: u32) -> Self {
        let rate = SampleRate::new(hertz).unwrap();
        let checked = Arc::new(graph.check().unwrap());
        score.check(graph).unwrap();
        let played = PlayedScore::new(&checked, score, rate, QUIET);
        let request = TimingRequest {
            rate,
            channels: 2,
            shortest_block: 64,
            quiet: QUIET,
            peaks: &|key, knob| played.peak(key, knob),
        };
        let timing = Timing::measure(&checked, &request).unwrap();
        Self {
            machine: Machine::new(checked, timing, 2, LONGEST).unwrap(),
            score: played,
            rate,
            onset: crate::Onset::default(),
        }
    }

    /// Левый канал с отсчёта `first`, посчитанный блоками указанной длины по кругу.
    fn play(
        &mut self,
        first: i64,
        frames: usize,
        blocks: &[u32],
        entry: impl Fn(i64) -> f32,
    ) -> Vec<f32> {
        let mut heard = Vec::new();
        let mut sizes = blocks.iter().cycle();
        while heard.len() < frames {
            let block = Block {
                first_frame: first + heard.len() as i64,
                frames: *sizes.next().unwrap(),
                rate: self.rate,
                layout: Layout::new(2, Arrangement::Interleaved).unwrap(),
                direction: Direction::Forward,
                generation: Generation::default(),
                onset: self.onset,
            };
            let sound: Vec<f32> = block
                .places()
                .flat_map(|frame| [entry(frame), -entry(frame)])
                .collect();
            let mut told = vec![0.0; block.samples()];
            self.machine.process(&block, &self.score, &sound, &mut told);
            for pair in told.as_chunks::<2>().0 {
                heard.push(pair[0]);
            }
        }
        heard.truncate(frames);
        heard
    }
}

const SILENCE: fn(i64) -> f32 = |_| 0.0;
const VARIOUS: [u32; 5] = [512, 37, 480, 1, 129];

/// Удар → задержка с повтором → сведение с дорожкой.
fn echo() -> Graph {
    Graph {
        nodes: vec![node(1, "impulses"), node(2, "delay"), node(3, "mixer")],
        links: vec![
            link(of(1), 2, "input"),
            link(of(2), 3, "first"),
            link(Origin::Entry, 3, "second"),
        ],
        exit: NodeKey(3),
    }
}

fn echo_score(rate: SampleRate, struck: i64) -> Score {
    Score::default()
        .with_knob(NodeKey(1), id("level"), 100.0)
        .with_strikes(NodeKey(1), vec![strike(1, rate, struck)])
        .with_knob(NodeKey(2), id("time"), 0.01)
        .with_knob(NodeKey(2), id("feedback"), 50.0)
        .with_knob(NodeKey(2), id("mix"), 50.0)
}

/// Звук, взятый с середины, нарастает у самого генератора: повторы в эхе уже плавные. Обработка сама ничего не глушит, а
/// тому, что началось давно, нарастать незачем.
#[test]
fn a_generator_rises_when_the_sound_is_taken_from_the_middle() {
    let hertz = 48_000;
    let rate = SampleRate::new(hertz).unwrap();
    let score = echo_score(rate, 700)
        .with_strikes(NodeKey(1), vec![strike(1, rate, 700), strike(2, rate, 900)]);
    let whole = Player::new(&echo(), &score, hertz).play(700, 1000, &VARIOUS, |_| 0.25);
    let onset = |at| crate::Onset { at, frames: 100 };
    let mut player = Player::new(&echo(), &score, hertz);
    player.onset = onset(700);
    let risen = player.play(700, 1000, &VARIOUS, |_| 0.25);
    // Вход глушит тот, кто его читает, а не граф.
    let quiet = |frame: usize| (whole[frame] - risen[frame]) / (whole[frame] - 0.25);
    assert!((quiet(0) - 0.99).abs() < 1e-4, "{}", quiet(0));
    assert!((quiet(480) - 0.99).abs() < 1e-4, "повтор первого удара");
    assert_eq!(risen[200], whole[200], "второй удар уже в полную силу");
    let mut player = Player::new(&echo(), &score, hertz);
    player.onset = onset(700 - 100);
    assert_eq!(player.play(700, 1000, &VARIOUS, |_| 0.25), whole);
}

/// Импульс и каждый его повтор стоят точно на своих отсчётах и на 44,1, и на 48 кГц.
#[test]
fn an_impulse_and_its_repeats_stand_on_exact_samples() {
    for hertz in [44_100, 48_000] {
        let rate = SampleRate::new(hertz).unwrap();
        let step = hertz as usize / 100;
        let struck = 700;
        let mut player = Player::new(&echo(), &echo_score(rate, struck), hertz);
        let heard = player.play(
            0,
            4000,
            &[LONGEST],
            |frame| if frame == 3 { 0.25 } else { 0.0 },
        );
        let struck = struck as usize;
        let mut expected = vec![0.0; heard.len()];
        expected[3] = 0.25;
        expected[struck] = 0.5;
        let mut repeat = 0.5;
        for at in (struck + step..expected.len()).step_by(step) {
            expected[at] = repeat;
            repeat *= 0.5;
        }
        assert_eq!(heard, expected, "{hertz} Гц");
    }
}

/// Нарезка на блоки не меняет ни одного бита, даже когда блоки все разные.
#[test]
fn blocks_of_any_length_give_the_same_bits() {
    let rate = SampleRate::new(44_100).unwrap();
    let mut graph = echo();
    graph.nodes.extend([node(4, "sine"), node(5, "soften")]);
    graph.links.extend([
        link(of(4), 5, "input"),
        link(of(5), 3, "third"),
        link(of(4), 3, "fourth"),
    ]);
    let glide = vec![
        Point {
            at: rate.start_of(500),
            value: 200.0,
            course: Course::Line,
        },
        Point {
            at: rate.start_of(2500),
            value: 900.0,
            course: Course::Step,
        },
    ];
    let score = echo_score(rate, 511).with_curve(NodeKey(4), id("frequency"), glide);
    let entry = |frame: i64| (frame % 100) as f32 / 1000.0;
    let play = |blocks: &[u32]| Player::new(&graph, &score, 44_100).play(0, 5000, blocks, entry);
    let whole = play(&[LONGEST]);
    assert!(whole.iter().fold(0.0f32, |top, one| top.max(one.abs())) > 0.3);
    for blocks in [&[64][..], &[128], &[256], &VARIOUS] {
        assert!(play(blocks) == whole, "{blocks:?}");
    }
}

/// С середины после прогрева звучит то же, что при сплошном чтении: разница тише объявленной тишины.
#[test]
fn a_start_in_the_middle_after_a_warm_up_continues_the_whole() {
    let rate = SampleRate::new(48_000).unwrap();
    let mut heard_from_outside = echo();
    heard_from_outside.links[0].from = Origin::Entry;
    let mut player = Player::new(&heard_from_outside, &echo_score(rate, 100), 48_000);
    let entry = |frame: i64| crate::wave::noise(1, frame as u32) * 0.25;
    let whole = player.play(0, 30_000, &[LONGEST], entry);
    let warm_up = player.machine.timing().warm_up.frames().unwrap() as i64;
    let start = 20_001;
    player.machine.reset();
    let middle = player.play(start - warm_up, warm_up as usize + 2000, &VARIOUS, entry);
    let apart = middle[warm_up as usize..]
        .iter()
        .zip(&whole[start as usize..]);
    let worst = apart
        .map(|(one, other)| (one - other).abs())
        .fold(0.0, f32::max);
    assert!(worst < QUIET, "{worst}");
    // Без прогрева повторов ещё нет, и разница слышна.
    player.machine.reset();
    let cold = player.play(start, 2000, &[LONGEST], entry);
    let apart = cold.iter().zip(&whole[start as usize..]);
    assert!(
        apart
            .map(|(one, other)| (one - other).abs())
            .fold(0.0, f32::max)
            > 0.05
    );
}

/// Синусу прогрев не нужен вовсе: с любого места фаза та же, что при проигрывании с начала.
#[test]
fn a_tone_has_the_same_phase_from_any_place() {
    let graph = Graph {
        nodes: vec![node(1, "sine")],
        links: vec![],
        exit: NodeKey(1),
    };
    let score = Score::default().with_knob(NodeKey(1), id("frequency"), 987.65);
    let mut player = Player::new(&graph, &score, 48_000);
    assert_eq!(player.machine.timing().warm_up, crate::Lasting::NONE);
    let whole = player.play(0, 60_000, &[LONGEST], SILENCE);
    for start in [1, 4096, 48_007] {
        let middle = player.play(start as i64, 1000, &[100], SILENCE);
        let apart = middle.iter().zip(&whole[start..]);
        let worst = apart
            .map(|(one, other)| (one - other).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1e-6, "с отсчёта {start}: {worst}");
    }
    // И это та самая волна, а не просто похожая на себя.
    let at = 48_007;
    let exact = (987.65 * f64::from(at) / 48_000.0 * std::f64::consts::TAU).sin() * 0.2;
    assert!((f64::from(whole[at as usize]) - exact).abs() < 1e-5);
}

/// Импульс идёт двумя ветвями, одна заглядывает на 32 отсчёта вперёд. На выходе обе встречаются в одном отсчёте.
#[test]
fn parallel_branches_meet_on_the_same_sample() {
    let graph = Graph {
        nodes: vec![node(1, "soften"), node(2, "mixer")],
        links: vec![
            link(Origin::Entry, 1, "input"),
            link(of(1), 2, "first"),
            link(Origin::Entry, 2, "second"),
        ],
        exit: NodeKey(2),
    };
    let score = Score::default().with_knob(NodeKey(1), id("reach"), 3.0);
    let mut player = Player::new(&graph, &score, 48_000);
    let latency = player.machine.timing().latency as usize;
    assert_eq!(latency, 32);
    let heard = player.play(0, 400, &[64], |frame| if frame == 200 { 1.0 } else { 0.0 });
    let heard = &heard[latency..];
    let around: Vec<f32> = heard[196..=204].to_vec();
    assert_eq!(
        around,
        [0.0, 0.0625, 0.125, 0.1875, 1.25, 0.1875, 0.125, 0.0625, 0.0]
    );
}

/// Выход возвращается на вход через задержку: круг с памятью звучит, а его повторы стоят на своих местах.
#[test]
fn a_delayed_circle_repeats_what_it_heard() {
    let graph = Graph {
        nodes: vec![node(1, "mixer"), node(2, "gain")],
        links: vec![
            link(Origin::Entry, 1, "first"),
            link(of(1), 2, "input"),
            Link {
                passage: Passage::Delayed {
                    by: Length::Frames(100),
                    settles_in: Length::Seconds(0.1),
                },
                ..link(of(2), 1, "second")
            },
        ],
        exit: NodeKey(1),
    };
    let score = Score::default().with_knob(NodeKey(2), id("level"), 50.0);
    let click = |frame| if frame == 10 { 1.0 } else { 0.0 };
    for blocks in [&[64][..], &[LONGEST], &VARIOUS] {
        let heard = Player::new(&graph, &score, 48_000).play(0, 400, blocks, click);
        let loud = heard
            .iter()
            .enumerate()
            .filter(|(_, sample)| **sample != 0.0);
        let loud: Vec<(usize, f32)> = loud.map(|(at, sample)| (at, *sample)).collect();
        assert_eq!(
            loud,
            [(10, 1.0), (110, 0.5), (210, 0.25), (310, 0.125)],
            "{blocks:?}"
        );
    }
}

/// Скачок громкости на начале каждого кадра видео слышен на отсчёте, который звучит в этот момент, на любой
/// частоте кадров.
#[test]
fn automation_follows_pictures_of_any_rate() {
    let graph = Graph {
        nodes: vec![node(1, "gain")],
        links: vec![link(Origin::Entry, 1, "input")],
        exit: NodeKey(1),
    };
    for (numerator, denominator) in [(24_000, 1001), (60, 1)] {
        for hertz in [44_100, 48_000] {
            let video = VideoRate::new(numerator, denominator).unwrap();
            let rate = SampleRate::new(hertz).unwrap();
            let steps = (0..50).map(|picture| Point {
                at: video.start_of(picture),
                value: if picture % 2 == 0 { 0.0 } else { 100.0 },
                course: Course::Step,
            });
            let score = Score::default().with_curve(NodeKey(1), id("level"), steps.collect());
            let heard = Player::new(&graph, &score, hertz).play(0, 30_000, &[128], |_| 0.5);
            for (at, sample) in heard.iter().enumerate() {
                let picture = video.picture_at(rate.start_of(at as i64 + 1)).min(49);
                let next = video.picture_at(rate.start_of(at as i64)).min(49);
                // Отсчёт, внутри которого начинается кадр, уже принадлежит этому кадру.
                let begins_inside = rate.frame_at(video.start_of(picture)) == at as i64;
                let shown = if begins_inside { picture } else { next };
                let expected = if shown % 2 == 0 { 0.0 } else { 0.5 };
                assert_eq!(
                    *sample, expected,
                    "{numerator}/{denominator}, {hertz} Гц, {at}"
                );
            }
        }
    }
}

#[test]
fn a_node_without_a_kernel_is_named() {
    let samples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let knock = Node::from_files(NodeFiles::read(&samples.join("knock")).unwrap()).unwrap();
    let graph = Graph {
        nodes: vec![(NodeKey(4), knock)],
        links: vec![],
        exit: NodeKey(4),
    };
    let checked = Arc::new(graph.check().unwrap());
    let request = TimingRequest {
        rate: SampleRate::new(48_000).unwrap(),
        channels: 2,
        shortest_block: 64,
        quiet: QUIET,
        peaks: &|_, _| 0.1,
    };
    let timing = Timing::measure(&checked, &request).unwrap();
    let refusal = Machine::new(checked, timing, 2, LONGEST).err();
    assert_eq!(refusal, Some(NoReference(NodeKey(4))));
}
