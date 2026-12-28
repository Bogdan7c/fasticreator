//! Обработки на слух: что фильтр пропускает, сколько звенит зал, где стоят повторы и чем насыщение не портит звук.
mod support;

use sound::*;
use std::f64::consts::TAU;
use support::*;

/// На сколько децибел узел меняет громкость ровного тона.
fn gain_at(name: &str, score: &Score, hertz: f64) -> f64 {
    let sound = heard_with(&alone(name), score, 1.5, RATE, tone(hertz, 0.25, RATE));
    let (_, loudness) = sound
        .part(0.7, 1.4)
        .spectrum()
        .loudest(hertz * 0.9, hertz * 1.1);
    decibels(loudness / 0.25)
}

/// Низ проходит, верх падает на 12 дБ за октаву, и наоборот; полоса держит свою середину. Резонанс поднимает срез.
#[test]
fn a_filter_lets_through_what_it_promises() {
    let kind = |number: f32, resonance: f32| {
        Score::default().set(&[
            ("kind", number),
            ("cutoff", 1000.0),
            ("resonance", resonance),
        ])
    };
    let near = |told: f64, expected: f64| (told - expected).abs() < 1.2;
    for (number, resonance, hertz, expected) in [
        (0.0, 0.0, 100.0, 0.0),
        (0.0, 0.0, 1000.0, -3.0),
        (0.0, 0.0, 4000.0, -24.5),
        (1.0, 0.0, 10_000.0, 0.0),
        (1.0, 0.0, 250.0, -24.0),
        (2.0, 60.0, 1000.0, 0.0),
        (2.0, 60.0, 100.0, -30.8),
    ] {
        let told = gain_at("filter", &kind(number, resonance), hertz);
        assert!(
            near(told, expected),
            "вид {number}, {hertz} Гц: {told:.1} дБ вместо {expected}"
        );
    }
    let ringing = gain_at("filter", &kind(0.0, 100.0), 1000.0);
    assert!((6.0..10.0).contains(&ringing), "{ringing:.1}");
}

/// Вид фильтра сменили посреди тона: звук перетекает, а не щёлкает.
#[test]
fn a_new_kind_of_filter_comes_without_a_click() {
    let kinds = vec![
        point(0.0, 0.0, Course::Step),
        point(0.5, 1.0, Course::Step),
        point(0.8, 2.0, Course::Step),
    ];
    let score = Score::default()
        .set(&[("cutoff", 200.0)])
        .with_curve(KEY, id("kind"), kinds);
    let entry = tone(200.0, 0.5, RATE);
    let sound = heard_with(&alone("filter"), &score, 1.2, RATE, entry);
    let middle = sound.middle();
    let steepest = middle.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    let steepest = steepest.fold(0.0, f64::max);
    let own = 0.5 * TAU * 200.0 / f64::from(RATE);
    assert!(
        steepest < own * 1.5,
        "{steepest} при наклоне самого тона {own}"
    );
}

/// Хлопок в зале: за сколько эхо падает на 60 дБ, столько и стоит на ручке, при любом размере. Начало густое, а на
/// собственных нотах зал не звенит: в хвосте нет повторяющегося рисунка. Левое эхо не похоже на правое.
#[test]
fn a_room_rings_as_long_as_its_knob_says_and_does_not_buzz() {
    for (size, decay) in [(15.0, 0.6), (60.0, 2.5), (100.0, 6.0)] {
        let clap = graph(
            vec![node("impulses"), node("reverb")],
            vec![link(of(1), 2, "input")],
        );
        let score = Score::default()
            .with_strikes(KEY, vec![strike(1, 0.0)])
            .with_knob(KEY, id("level"), 100.0);
        let room = [
            ("size", size),
            ("decay", decay),
            ("mix", 100.0),
            ("delay", 0.0),
            ("damping", 0.0),
        ];
        let score = room.into_iter().fold(score, |score, (knob, value)| {
            score.with_knob(NodeKey(2), id(knob), value)
        });
        let sound = heard(&clap, &score, f64::from(decay) * 1.6 + 1.0, RATE);
        let left = sound.channel(0);
        // Сколько энергии ещё впереди: по наклону этой линии меряют залы.
        let mut left_over = vec![0.0; left.len() + 1];
        for index in (0..left.len()).rev() {
            left_over[index] = left_over[index + 1] + left[index] * left[index];
        }
        let falls_to = |level: f64| {
            let place = left_over
                .iter()
                .position(|rest| 10.0 * (rest / left_over[0]).log10() < level);
            place.unwrap() as f64 / f64::from(RATE)
        };
        let told = 2.0 * (falls_to(-38.0) - falls_to(-8.0));
        let ratio = told / f64::from(decay);
        assert!(
            (0.8..1.1).contains(&ratio),
            "{size} %, {decay} с: {told:.2} с"
        );
        // Доля отсчётов дальше обычного разброса: у густого шума она та же, что у случайных чисел.
        let density = |from: f64| {
            let part = sound.part(from, from + 0.02).channel(0);
            let spread = (part.iter().map(|one| one * one).sum::<f64>() / part.len() as f64).sqrt();
            let far = part.iter().filter(|one| one.abs() > spread).count();
            far as f64 / part.len() as f64 / 0.3173
        };
        assert!(density(0.2) > 0.8, "{size} %: {:.2}", density(0.2));
        let tail = sound.part(f64::from(decay) * 0.3, f64::from(decay) * 0.3 + 0.35);
        let buzz = likeness(&tail.channel(0));
        assert!(buzz < 0.2, "{size} %: {buzz:.2}");
        let [one, other] = [0, 1].map(|channel| tail.channel(channel));
        let along: f64 = one.iter().zip(&other).map(|(one, other)| one * other).sum();
        let power = |samples: &[f64]| samples.iter().map(|one| one * one).sum::<f64>();
        assert!((along / (power(&one) * power(&other)).sqrt()).abs() < 0.1);
        // Хвост кончается не позже, чем обещано.
        let promised = Player::new(&clap, &score, RATE)
            .timing()
            .tail
            .frames()
            .unwrap();
        let after = sound.frames.get(promised as usize..).unwrap_or_default();
        assert!(after.iter().flatten().all(|sample| sample.abs() < QUIET));
    }
}

/// Насколько хвост похож на самого себя, сдвинутого на 4–100 мс. Спад при этом выравнивают.
fn likeness(tail: &[f64]) -> f64 {
    let window = 960;
    let level: Vec<f64> = tail
        .windows(window)
        .map(|part| (part.iter().map(|one| one * one).sum::<f64>() / window as f64).sqrt())
        .collect();
    // Соседние отсчёты похожи всегда: разность оставляет только рисунок.
    let even: Vec<f64> = (1..level.len())
        .map(|at| (tail[at] - tail[at - 1]) / level[at])
        .collect();
    let whole: f64 = even.iter().map(|one| one * one).sum();
    let likeness = (200..4800).step_by(1).map(|shift| {
        let pairs = even.iter().zip(&even[shift..]);
        pairs.map(|(one, other)| one * other).sum::<f64>().abs() / whole
    });
    likeness.fold(0.0, f64::max)
}

/// Повторы стоят через время на ручке, слева и справа по очереди, каждый тише прошлого.
#[test]
fn an_echo_walks_from_side_to_side() {
    let score = Score::default().set(&[
        ("time", 0.25),
        ("feedback", 50.0),
        ("damping", 0.0),
        ("width", 100.0),
        ("mix", 100.0),
    ]);
    let click = |frame: i64, _: usize| if frame == 100 { 0.8 } else { 0.0 };
    let sound = heard_with(&alone("echo"), &score, 1.3, RATE, click);
    for turn in 1..=4usize {
        let place = 100 + turn * 12_000;
        let around = sound.frames[place - 2..place + 30].iter();
        let [left, right] = around.fold([0.0f32; 2], |top, one| {
            [top[0].max(one[0].abs()), top[1].max(one[1].abs())]
        });
        let expected = 0.8 * std::f32::consts::SQRT_2 * 0.5f32.powi(turn as i32 - 1);
        let (own, other) = if turn % 2 == 1 {
            (left, right)
        } else {
            (right, left)
        };
        assert!(
            own > expected * 0.4 && other < 1e-6,
            "{turn}: {left} и {right}"
        );
        assert!(
            sound.frames[place - 200..place - 2]
                .iter()
                .all(|one| one[0].abs() < 1e-6)
        );
    }
}

/// Эхо в долях такта идёт за темпом: после смены темпа повторы встают на новые доли.
#[test]
fn an_echo_in_beats_follows_the_tempo() {
    let tempo = |bpm| Tempo::from_bpm(bpm).unwrap();
    let map = TempoMap::steady(tempo(120.0), Meter::COMMON);
    let map = map.with_tempo(Beat::new(8, 0, 1), tempo(90.0)).unwrap();
    let eighth = Beat::new(0, 1, 2);
    let score = Score::default()
        .set(&[
            ("feedback", 0.0),
            ("damping", 0.0),
            ("width", 0.0),
            ("mix", 100.0),
        ])
        .with_beats(KEY, id("time"), eighth, &map);
    let clicks = [48_000i64, 7 * 48_000];
    let entry = |frame: i64, _: usize| if clicks.contains(&frame) { 0.5 } else { 0.0 };
    let sound = heard_with(&alone("echo"), &score, 8.0, RATE, entry);
    let loud: Vec<usize> = (0..sound.frames.len())
        .filter(|place| sound.frames[*place][0].abs() > 0.1)
        .collect();
    // Восьмая на 120 — четверть секунды, на 90 — треть.
    assert_eq!(loud, [48_000 + 12_000, 7 * 48_000 + 16_000]);
}

/// Насыщение добавляет тёплые гармоники, а ложных нот не даёт: тон в 5 кГц на 44,1 кГц возвращал бы их из-за края.
#[test]
fn saturation_adds_warmth_without_false_tones() {
    let score = Score::default().set(&[("amount", 60.0)]);
    let warm = heard_with(
        &alone("saturate"),
        &score,
        1.0,
        RATE,
        tone(300.0, 0.7, RATE),
    );
    let spectrum = warm.part(0.1, 0.9).spectrum();
    let at = |hertz: f64| spectrum.loudest(hertz - 10.0, hertz + 10.0).1;
    let third = decibels(at(900.0) / at(300.0));
    assert!((-25.0..-8.0).contains(&third), "{third:.1}");
    assert!(
        decibels(at(600.0) / at(300.0)) < -80.0,
        "чётных гармоник у ровного изгиба нет"
    );
    let hertz = 5000.0;
    let high = heard_with(
        &alone("saturate"),
        &score,
        1.0,
        44_100,
        tone(hertz, 0.7, 44_100),
    );
    let spectrum = high.part(0.1, 0.9).spectrum();
    // Седьмая гармоника, 35 кГц, вернулась бы нотой в 9,1 кГц, а пятая — в 19,1.
    let own = spectrum.loudest(hertz - 50.0, hertz + 50.0).1;
    let naive = naive_bend(0.7, 60.0, hertz);
    let naive = |hertz: f64| decibels(naive.loudest(hertz - 50.0, hertz + 50.0).1 / own);
    let told = |hertz: f64| decibels(spectrum.loudest(hertz - 50.0, hertz + 50.0).1 / own);
    assert!(
        told(9100.0) < naive(9100.0) - 20.0,
        "{:.1}, в лоб {:.1}",
        told(9100.0),
        naive(9100.0)
    );
    assert!(
        told(19_100.0) < naive(19_100.0) - 5.0,
        "{:.1}, в лоб {:.1}",
        told(19_100.0),
        naive(19_100.0)
    );
    // Тихий звук остаётся собой, верх у него не съеден.
    for hertz in [1000.0, 12_000.0, 16_000.0] {
        let entry = tone(hertz, 0.01, RATE);
        let quiet = heard_with(
            &alone("saturate"),
            &Score::default().set(&[("amount", 0.0)]),
            0.5,
            RATE,
            entry,
        );
        let told = decibels(
            quiet
                .part(0.1, 0.4)
                .spectrum()
                .loudest(hertz - 50.0, hertz + 50.0)
                .1
                / 0.01,
        );
        assert!(told.abs() < 0.2, "{hertz} Гц: {told:.2} дБ");
    }
}

/// Тот же изгиб без усреднения: с ним сравнивают.
fn naive_bend(loudness: f64, amount: f64, hertz: f64) -> Spectrum {
    let push = 8.0 * amount / 100.0;
    let samples = (0..35_280).map(|frame| {
        let sample = (f64::from(frame) * hertz / 44_100.0 * TAU).sin() * loudness;
        sample * (1.0 + push * push).sqrt() / (1.0 + push * push * sample * sample).sqrt()
    });
    Spectrum::of(&samples.collect::<Vec<_>>(), 44_100)
}

/// Хорус делает из одного голоса несколько: каналы расходятся, вокруг тона появляется дрожание, громкость прежняя.
#[test]
fn a_chorus_spreads_a_plain_tone() {
    let entry = tone(440.0, 0.3, RATE);
    let score = Score::default();
    let sound = heard_with(&alone("chorus"), &score, 4.0, RATE, entry).part(0.5, 4.0);
    let [left, right] = [0, 1].map(|channel| sound.channel(channel));
    let along: f64 = left
        .iter()
        .zip(&right)
        .map(|(one, other)| one * other)
        .sum();
    let power = |samples: &[f64]| samples.iter().map(|one| one * one).sum::<f64>();
    let likeness = along / (power(&left) * power(&right)).sqrt();
    assert!(likeness < 0.95, "{likeness:.3}");
    let plain = decibels(0.3 / 2f64.sqrt());
    assert!(
        (sound.loudness_db() - plain).abs() < 4.0,
        "{:.1}",
        sound.loudness_db()
    );
}

/// Бочка отодвигает аккорд и возвращает его за время на ручке, а сама дальше не идёт.
#[test]
fn a_kick_pushes_the_chord_aside() {
    let ducked = graph(
        vec![node("sine"), node("drum"), node("duck")],
        vec![link(of(1), 3, "input"), link(of(2), 3, "key")],
    );
    let score = Score::default()
        .with_strikes(NodeKey(2), vec![strike(1, 0.5)])
        .with_knob(NodeKey(2), id("decay"), 0.4)
        .with_knob(NodeKey(3), id("amount"), 90.0)
        .with_knob(NodeKey(3), id("release"), 0.4);
    let sound = heard(&ducked, &score, 1.5, RATE);
    let level = |from: f64| sound.part(from, from + 0.03).loudness_db();
    assert!(
        level(0.55) < level(0.4) - 12.0,
        "{:.1} и {:.1}",
        level(0.4),
        level(0.55)
    );
    assert!((level(1.35) - level(0.4)).abs() < 0.3, "{:.1}", level(1.35));
    // Слышен один тон: барабан только ведёт.
    let spectrum = sound.part(0.5, 0.7).spectrum();
    assert!(spectrum.band(20.0, 200.0) < spectrum.band(400.0, 480.0) * 0.05);
}

/// Место и ширина: в моно каналы равны, на краю звучит один, а мощность вместе прежняя.
#[test]
fn stereo_places_and_narrows() {
    let play = |knobs: &[(&str, f32)]| {
        heard_with(
            &alone("stereo"),
            &Score::default().set(knobs),
            0.2,
            RATE,
            hiss,
        )
    };
    let whole = play(&[]);
    assert!(
        whole
            .frames
            .iter()
            .zip(0..)
            .all(|(told, frame)| told[0] == hiss(frame, 0))
    );
    assert!(
        play(&[("width", 0.0)])
            .frames
            .iter()
            .all(|[left, right]| left == right)
    );
    let mono = [("width", 0.0)];
    let middle = play(&mono).loudness_db();
    let edge = heard_with(
        &alone("stereo"),
        &Score::default().set(&mono).set(&[("pan", 100.0)]),
        0.2,
        RATE,
        hiss,
    );
    assert!(edge.frames.iter().all(|[left, _]| *left == 0.0));
    assert!((edge.loudness_db() - middle).abs() < 0.05);
}
