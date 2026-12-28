//! Обещания, которые держит каждый встроенный узел: блоки ничего не меняют, с середины звучит то же, испорченных
//! чисел не бывает, а хвост и прогрев объявлены честно.
mod support;

use property::KnobKind;
use sound::*;
use support::*;

const VARIOUS: [u32; 6] = [1024, 37, 480, 1, 129, 64];

/// Ноты и удары для узла, который их слышит: на краях блоков, внахлёст, со скольжением и панорамой.
fn busy(name: &str) -> Score {
    let node = node(name);
    let mut score = Score::default();
    if let Some(port) = node.notes() {
        let notes = (0u8..14).map(|number| {
            let from = f64::from(number) * 0.17;
            let pitch = 38.0 + f32::from(number * 7 % 24) + 0.25;
            let mut note = note(u64::from(number), from, from + 0.31, pitch);
            note.strength = 0.4 + f32::from(number % 4) * 0.2;
            for knob in &port.expression {
                note = note.with(knob.id(), f32::from(number) * 12.0 - 60.0);
            }
            note
        });
        score = score.plus_notes(KEY, notes.collect());
    }
    if node.hits().is_some() {
        let strikes = (0..9).map(|number| strike(number, number as f64 * 0.29 + 0.05));
        score = score.with_strikes(KEY, strikes.collect());
    }
    score
}

/// Каждая плавная ручка едет туда и обратно между краями ползунка, каждая — в своём темпе.
fn moving(name: &str) -> Score {
    let mut score = busy(name);
    for (number, knob) in (1u8..).zip(node(name).knobs()) {
        let KnobKind::Number(range) = knob.kind() else {
            continue;
        };
        let slider = range.slider();
        let points = (0..30).map(|turn| {
            let moment = f64::from(turn) * (0.09 + 0.013 * f64::from(number));
            let value = if turn % 2 == 0 {
                range.default()
            } else {
                slider.least + (slider.most - slider.least) * 0.7
            };
            point(moment, value, Course::Line)
        });
        score = score.with_curve(KEY, knob.id(), points.collect());
    }
    score
}

fn names() -> impl Iterator<Item = &'static str> {
    built_in().iter().map(|node| node.id().as_str())
}

/// Нарезка на блоки не меняет ни одного бита ни у одного узла.
#[test]
fn blocks_of_any_length_give_the_same_bits() {
    for name in names() {
        let score = moving(name);
        let play = |blocks: &[u32]| {
            Player::new(&alone(name), &score, 44_100).play(0, 44_100, blocks, hiss)
        };
        let whole = play(&[LONGEST]);
        assert!(whole.peak() > 0.01, "{name} молчит");
        for blocks in [&[64][..], &[256], &VARIOUS] {
            assert!(play(blocks).frames == whole.frames, "{name}, {blocks:?}");
        }
    }
}

/// С середины, после объявленного прогрева, каждый узел звучит так же, как при сплошной игре: долгая нота, хвост
/// прошлой, эхо и зал уже на своих местах. Прогрева короче не хватило бы.
#[test]
fn a_start_in_the_middle_sounds_like_the_whole() {
    for name in names() {
        let score = moving(name);
        let mut player = Player::new(&alone(name), &score, RATE);
        let timing = player.timing();
        let warm_up = timing.warm_up.frames().unwrap() as i64 + i64::from(timing.latency);
        let start = warm_up.max(2 * i64::from(RATE)) + 77;
        let whole = player.play(0, start as usize + 6000, &[LONGEST], hiss);
        player.reset();
        let middle = player.play(start - warm_up, warm_up as usize + 6000, &VARIOUS, hiss);
        let cut = |sound: &Sound, from: i64| Sound {
            frames: sound.frames[from as usize..].to_vec(),
            rate: RATE,
        };
        let apart = cut(&middle, warm_up).apart(&cut(&whole, start));
        assert!(apart <= QUIET, "{name}: {apart:e}");
    }
}

/// Вход замолчал — и через объявленный хвост узел молчит тоже.
#[test]
fn a_tail_ends_when_it_was_promised() {
    for name in names() {
        let own = node(name);
        if own.kind() == NodeKind::Generator {
            continue;
        }
        let known: Vec<_> = [("time", 0.11), ("feedback", 40.0), ("decay", 0.9)]
            .into_iter()
            .filter(|(knob, _)| own.knob(id(knob)).is_some())
            .collect();
        let score = Score::default().set(&known);
        let mut player = Player::new(&alone(name), &score, RATE);
        let tail =
            player.timing().tail.frames().unwrap() as usize + player.timing().latency as usize;
        let entry = |frame: i64, channel| {
            if frame < 24_000 {
                hiss(frame, channel)
            } else {
                0.0
            }
        };
        let sound = player.play(0, 24_000 + tail + 4000, &[LONGEST], entry);
        let rest = &sound.frames[24_000 + tail..];
        let loudest = rest
            .iter()
            .flatten()
            .fold(0.0f32, |top, one| top.max(one.abs()));
        assert!(loudest <= QUIET, "{name}: {loudest:e} после хвоста");
    }
}

/// Ручки прыгают между крайними значениями каждые несколько миллисекунд, а на входе — полный размах и тишина. Ни
/// одного испорченного числа и ни одного выброса громче предела, за которым звук графа прижимают.
#[test]
fn no_knobs_can_break_the_sound() {
    const LOUDEST: f64 = 16.0;
    for name in names() {
        for (course, pace) in [
            (Course::Step, 0.0031),
            (Course::Line, 0.0007),
            (Course::Line, 0.041),
        ] {
            let own = node(name);
            let mut score = busy(name);
            for (number, knob) in (0u32..).zip(own.knobs()) {
                let ends = match knob.kind() {
                    KnobKind::Number(range) => [range.limits().least, range.limits().most],
                    KnobKind::Choice(choice) => [0.0, choice.options().len() as f32 - 1.0],
                    _ => [0.0, 1.0],
                };
                // Громкость, поднятая сама по себе, — не поломка: проверяют остальные ручки.
                let is_loudness = knob.id().as_str().ends_with("level");
                let points = (0..400u32).map(|turn| {
                    let draw = turn.wrapping_mul(2_654_435_761).wrapping_add(number * 977) >> 13;
                    let value = if is_loudness {
                        ends[1].min(100.0)
                    } else {
                        ends[(draw & 1) as usize]
                    };
                    point(f64::from(turn) * pace, value, course)
                });
                score = score.with_curve(KEY, knob.id(), points.collect());
            }
            let entry = |frame: i64, _| match frame / 3000 % 3 {
                0 => 1.0,
                1 => 0.0,
                _ => {
                    if frame % 2 == 0 {
                        1.0
                    } else {
                        -1.0
                    }
                }
            };
            let sound = heard_with(&alone(name), &score, 1.5, RATE, entry);
            assert!(sound.is_finite(), "{name}: не число");
            assert!(
                sound.peak() < LOUDEST,
                "{name}, {course:?} {pace}: {:.1}",
                sound.peak()
            );
        }
    }
}

/// Партитуру правят под звуком: ноту подняли, вторую убрали, ручку повернули. Слышно новое, а щелчка нет.
#[test]
fn an_edit_while_a_pad_plays_never_clicks() {
    let dark = |pitch: f32, brightness: f32, detune: f32| {
        let notes = vec![note(1, 0.0, 3.0, pitch), note(2, 0.0, 3.0, 31.0)];
        let notes = if detune > 0.0 {
            notes
        } else {
            notes[..1].to_vec()
        };
        Score::default()
            .set(&[
                ("brightness", brightness),
                ("detune", detune),
                ("attack", 0.05),
            ])
            .plus_notes(KEY, notes)
    };
    let nodes = alone("pad");
    let mut player = Player::new(&nodes, &dark(38.0, 0.0, 30.0), RATE);
    let mut sound = player.play(0, 48_000, &[256], SILENCE);
    let edited = Player::new(&nodes, &dark(41.0, 8.0, 0.0), RATE);
    player.score = edited.score.after(&player.score, 48_000, 240, 0);
    sound
        .frames
        .extend(player.play(48_000, 48_000, &[256], SILENCE).frames);
    let fresh = Player::new(&nodes, &dark(41.0, 8.0, 0.0), RATE).play(0, 96_000, &[256], SILENCE);
    let tail = |sound: &Sound| Sound {
        frames: sound.frames[48_000 + 240..].to_vec(),
        rate: RATE,
    };
    assert!(
        tail(&sound).apart(&tail(&fresh)) < 1e-6,
        "после правки звучит новая партитура"
    );
    let middle = sound.part(0.95, 1.05).middle();
    let moments = middle.windows(512).step_by(64);
    let above = moments.map(|moment| Spectrum::of(moment, RATE).band(4000.0, 24_000.0));
    let worst = decibels(above.fold(0.0, f64::max));
    assert!(worst < -70.0, "{worst:.1} дБ");
}

/// Посыл, группа и ведущий звук в одном графе: инструмент идёт и прямо, и через зал, группа складывается, а бочка
/// приглушает её. Ветви с разной задержкой встречаются в одном отсчёте.
#[test]
fn sends_groups_and_a_sidechain_meet_on_the_same_sample() {
    // Щелчок расходится на три дороги: прямую, через узел с заглядыванием вперёд и через приглушение с ключом.
    let studio = graph(
        vec![
            node("impulses"),
            node("soften"),
            node("gain"),
            node("duck"),
            node("mixer"),
        ],
        vec![
            link(of(1), 2, "input"),
            link(of(1), 3, "input"),
            link(of(3), 4, "input"),
            link(of(2), 4, "key"),
            link(of(1), 5, "first"),
            link(of(2), 5, "second"),
            link(of(4), 5, "third"),
        ],
    );
    let score = Score::default()
        .with_strikes(KEY, vec![strike(1, 0.1)])
        .with_knob(KEY, id("level"), 100.0)
        .with_knob(NodeKey(2), id("reach"), 0.0)
        .with_knob(NodeKey(4), id("amount"), 100.0)
        .with_knob(NodeKey(4), id("attack"), 0.001);
    let mut player = Player::new(&studio, &score, RATE);
    let latency = player.timing().latency as usize;
    assert_eq!(latency, 32);
    let sound = player.play(0, 9600, &[LONGEST], SILENCE);
    let loud: Vec<usize> = (0..sound.frames.len())
        .filter(|at| sound.frames[*at][0] != 0.0)
        .collect();
    assert_eq!(loud, [4800 + latency], "все дороги сошлись");
    // Прямая и сглаженная ветви целы, а приглушённая услышала ключ в тот же отсчёт и отступила.
    let told = sound.frames[4800 + latency][0];
    assert!((2.0..2.95).contains(&told), "{told}");
}

/// Каналов бывает сколько угодно. В моно звучит всё; в шести каналах инструмент стоит в двух передних и там тот же,
/// что в стерео, а обработка честно занимается каждым каналом. Кому раскладка не по силам, тот отказывается сразу.
#[test]
fn every_layout_is_played_or_refused() {
    const FRAMES: u32 = 12_000;
    let channel = |told: &[f32], of: usize, own: usize| -> Vec<f32> {
        told.iter().skip(own).step_by(of).copied().collect()
    };
    let is_heard = |samples: &[f32]| samples.iter().any(|sample| sample.abs() > 1e-3);
    for name in names() {
        let own = node(name);
        let play = |channels| heard_in(channels, &alone(name), &busy(name), FRAMES, hiss);
        assert!(is_heard(&play(1).unwrap()), "{name} молчит в моно");
        let stereo = play(2).unwrap();
        let six = match play(6) {
            Ok(six) => six,
            Err(refusal) => {
                assert_eq!(name, "stereo");
                assert!(refusal.to_string().contains("6 channels"), "{refusal}");
                continue;
            }
        };
        if own.notes().is_some() {
            for side in 0..6 {
                let told = channel(&six, 6, side);
                let expected = if side < 2 {
                    channel(&stereo, 2, side)
                } else {
                    vec![0.0; told.len()]
                };
                assert_eq!(told, expected, "{name}, канал {side}");
            }
        } else {
            for side in 0..6 {
                assert!(
                    is_heard(&channel(&six, 6, side)),
                    "{name}, канал {side} молчит"
                );
            }
        }
    }
}

/// Нота и удар встают на свой отсчёт на любой частоте, даже когда отсчёт не равен целому числу тиков.
#[test]
fn notes_and_strikes_land_on_their_samples_at_every_rate() {
    for hertz in [44_100, 48_000, 88_200, 96_000, 176_400, 192_000] {
        let rate = SampleRate::new(hertz).unwrap();
        let places = [0i64, 1, 255, 256, 1023, 4097, 7919, 12_345];
        let clicks = places.iter().zip(0..).map(|(frame, id)| Strike {
            id,
            at: rate.start_of(*frame),
            strength: 1.0,
        });
        let score = Score::default().with_strikes(KEY, clicks.collect());
        let sound = Player::new(&alone("impulses"), &score, hertz).play(0, 13_000, &[777], SILENCE);
        let struck = (0i64..)
            .zip(&sound.frames)
            .filter(|(_, sample)| sample[0] != 0.0);
        let struck: Vec<i64> = struck.map(|(frame, _)| frame).collect();
        assert_eq!(struck, places, "{hertz} Гц");
        for frame in places {
            let id = NoteId::once(1);
            let note = Note::new(
                id,
                rate.start_of(frame),
                rate.start_of(frame + 400),
                Pitch(60.0),
            );
            let score = Score::default()
                .set(&[("release", 0.005)])
                .plus_notes(KEY, vec![note]);
            let sound = Player::new(&alone("bass"), &score, hertz).play(0, 14_000, &[777], SILENCE);
            let is_heard = |sample: &[f32; 2]| sample[0] != 0.0;
            let first = sound.frames.iter().position(is_heard).unwrap() as i64;
            let last = sound.frames.iter().rposition(is_heard).unwrap() as i64;
            let tail = rate.frames_in(f64::from(0.005f32)) as i64;
            // Волна и атака начинаются с нуля, поэтому на самом первом отсчёте ноты ещё тихо, и на последнем уже.
            assert_eq!(first, frame + 1, "{hertz} Гц");
            assert!(
                (last - (frame + 400 + tail)).abs() <= 2,
                "{hertz} Гц: {last}"
            );
        }
    }
}

/// Инструмент не обязан быть шейдером или жить в этом крейте. Всё, что нужно исполнителю, лежит в задании на блок:
/// ноты с отсчётами, ручки и длина. Здесь его роль играет простой синус на Rust: по одному заданию он ставит ноты на свои
/// отсчёты и ведёт фазу через границы блоков без единого расхождения.
#[test]
fn an_instrument_of_any_kind_plays_from_the_same_orders() {
    let graph = alone("bell").check().unwrap();
    let rate = SampleRate::new(RATE).unwrap();
    let sliding = note(1, 0.1, 0.5, 57.0).with(id("pan"), -100.0);
    let score = Score::default()
        .set(&[("decay", 0.8)])
        .plus_notes(KEY, vec![sliding, note(2, 0.3, 0.9, 64.0)]);
    let played = PlayedScore::new(&graph, &score, rate, QUIET);
    let request = TimingRequest {
        rate,
        channels: 2,
        shortest_block: 64,
        quiet: QUIET,
        peaks: &|key, knob| played.peak(key, knob),
    };
    let timing = Timing::measure(&graph, &request).unwrap();
    let step = TimedStep {
        place: 0,
        step: &graph.steps()[0],
        timing: &timing.steps[0],
    };
    let outside = |orders: &Orders| -> Vec<f32> {
        let frames = 0..orders.frames as i32;
        let sound = frames.map(|frame| {
            let notes = orders.notes.iter().filter_map(|note| {
                let age = note.age(frame)?;
                let turns = f64::from(note.course.phase(age, 1.0).0) / 4_294_967_296.0;
                Some(
                    (turns * std::f64::consts::TAU).sin() as f32 * note.strength * note.fade(frame),
                )
            });
            notes.sum()
        });
        sound.collect()
    };
    let play = |block_frames: u32| -> Vec<f32> {
        let mut orders = Orders::default();
        let mut told = Vec::new();
        for first_frame in (0..i64::from(RATE)).step_by(block_frames as usize) {
            let block = Block {
                first_frame,
                frames: block_frames,
                rate,
                layout: Layout::interleaved(2),
                direction: Direction::Forward,
                generation: Generation::default(),
                onset: Onset::default(),
            };
            orders.collect(step, &block, &played);
            told.extend(outside(&orders));
        }
        told.truncate(RATE as usize);
        told
    };
    let whole = play(RATE);
    for block_frames in [64, 500, 4096] {
        assert_eq!(play(block_frames), whole, "{block_frames}");
    }
    assert_eq!(whole.iter().position(|sample| *sample != 0.0), Some(4801));
    let samples: Vec<f64> = whole[20_000..40_000]
        .iter()
        .map(|one| f64::from(*one))
        .collect();
    let (hertz, _) = Spectrum::of(&samples, RATE).loudest(300.0, 350.0);
    assert!((hertz - Pitch(64.0).hertz()).abs() < 0.3, "{hertz}");
}

/// Эхо, а за ним зал. Прогрев короче суммы их хвостов, но честен: с середины слышно то же, что при сплошной игре. А если
/// долгое эхо к этому месту уже убрали, прогрев короче ещё в разы, и звук всё равно тот же.
#[test]
fn a_chain_of_tails_warms_up_only_as_long_as_it_must() {
    let nodes = graph(
        vec![node("drum"), node("echo"), node("reverb")],
        vec![link(of(1), 2, "input"), link(of(2), 3, "input")],
    );
    let [echo, room] = [2, 3].map(NodeKey);
    let score = |feedback: Vec<Point>| {
        let strikes = (0..60).map(|number| strike(number, number as f64 * 0.17));
        Score::default()
            .with_strikes(NodeKey(1), strikes.collect())
            .with_knob(echo, id("time"), 0.21)
            .with_curve(echo, id("feedback"), feedback)
            .with_knob(room, id("decay"), 1.4)
            .with_knob(room, id("mix"), 60.0)
    };
    let steady = score(vec![point(0.0, 62.0, Course::Step)]);
    let calmed = score(vec![
        point(0.0, 85.0, Course::Step),
        point(3.0, 20.0, Course::Step),
    ]);
    let place = 8 * i64::from(RATE) + 77;
    let warm_ups = [&steady, &calmed].map(|score| {
        let mut player = Player::new(&nodes, score, RATE);
        let checked = nodes.check().unwrap();
        let played = PlayedScore::new(&checked, score, SampleRate::new(RATE).unwrap(), QUIET);
        let whole = player.timing().warm_up;
        let warm_up = player
            .timing()
            .warm_up_before(&checked, &played, QUIET, place);
        assert!(warm_up <= whole);
        let warm_up = warm_up.frames().unwrap() as i64;
        let expected = player.play(0, place as usize + 6000, &[LONGEST], SILENCE);
        player.reset();
        let middle = player.play(place - warm_up, warm_up as usize + 6000, &VARIOUS, SILENCE);
        let cut = |sound: &Sound, from: i64| Sound {
            frames: sound.frames[from as usize..].to_vec(),
            rate: RATE,
        };
        let expected = cut(&expected, place);
        assert!(expected.peak() > 0.05, "есть что сравнивать");
        let apart = cut(&middle, warm_up).apart(&expected);
        assert!(apart <= QUIET, "{apart:e} после {warm_up}");
        warm_up as f64 / f64::from(RATE)
    });
    // Порознь: эхо 20 повторов по 0,21 с и секунда на ручку, зал 1,4 с на 60 дБ и 0,7 с на размер.
    let apart = 20.0 * 0.21 + 0.21 + 1.0 + 1.4 * 4.0 / 3.0 + 0.72;
    assert!(warm_ups[0] < apart - 0.8, "{warm_ups:?} против {apart}");
    assert!(warm_ups[1] < warm_ups[0] * 0.7, "{warm_ups:?}");
}
