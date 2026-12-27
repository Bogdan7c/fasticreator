//! Граф узлов доходит до самой звуковой карты: от правки монтажа до отсчётов, которые она забрала.
use super::*;
use crate::{
    audio::{GraphSettings, PreparedGraph, SoundWorkshop, TrackGraph},
    test_support::{CANVAS, gpu, own_gpu},
    timeline::{AudioEffect, AudioTrack, Balance, GainCurve},
};
use gpu::{Gpu, Lane, TimingFeed};
use sound::{Graph, Id, Link, NodeKey, Origin, Passage, Score, built_in_node};

const GAIN: NodeKey = NodeKey(1);

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

/// Усиление на дорожке: по отсчёту видно и его место, и громкость.
fn gain(gpu: Gpu) -> PreparedGraph {
    let graph = Graph {
        nodes: vec![(GAIN, built_in_node(id("gain")).unwrap().clone())],
        links: vec![Link {
            from: Origin::Entry,
            to: GAIN,
            port: id("input"),
            passage: Passage::Instant,
        }],
        exit: GAIN,
    };
    let workshop = SoundWorkshop::on_card(gpu, GraphSettings::default());
    workshop.prepare(&graph).unwrap()
}

fn montage(graph: &PreparedGraph, level: f32) -> Timeline {
    let score = Score::default().with_knob(GAIN, id("level"), level);
    let show = TrackGraph::new(graph.clone(), score).unwrap();
    let mut montage = ramp_montage();
    montage.audio_tracks = vec![AudioTrack {
        id: 70,
        height: 0,
        gain: 1.0,
        balance: Balance::CENTER,
        effects: vec![AudioEffect::Graph(show)].into(),
        automation: GainCurve::default(),
    }];
    montage
}

/// Проигрыватель целиком, с потоком звука и картой. Прыжок посреди игры и ручка, повёрнутая на ходу, слышны на своих
/// местах, и ни один отсчёт не потерян, не повторён и не сдвинут.
#[test]
fn the_sound_of_a_graph_reaches_the_card() {
    let card = StandCard::default();
    let graph = gain(gpu());
    let player = player_on(&card, montage(&graph, 50.0));
    player.set_soft_edge(SoftEdge::NONE);
    let heard_at = |from: f64, frames: u64| {
        let first_frame = (from * f64::from(RATE)) as i64;
        wait_for(|| {
            let run = player.card_report().run;
            run.filter(|run| run.first_frame == first_frame && run.frames > frames)
        })
    };
    player.play(1.0);
    heard_at(0.0, 5_000);
    let before = card.played().len();
    player.seek(seconds(3.0));
    heard_at(3.0, 10_000);
    player.set_content(Arc::new(montage(&graph, 100.0)), CANVAS);
    // Запас проигрывателя — треть секунды: новая громкость слышна после него.
    let run = heard_at(3.0, 40_000);
    player.pause();
    wait_for(|| card.played().ends_with(&[0.0; 512]).then_some(()));
    assert_eq!(player.poll().sound_issues, vec![]);

    let first = 3 * i64::from(RATE);
    // Место монтажа, которое называет отсчёт при такой громкости.
    let is_at = |sample: f32, level: f64, frame: i64| {
        let place = f64::from(sample) * 10.0 / level * f64::from(RATE);
        (place - frame as f64).abs() < 1.0
    };
    let played = card.played().split_off(before);
    let begins = played.iter().position(|sample| is_at(*sample, 0.5, first));
    // На занятой машине карта успевает опустошить запас и добавляет от себя тишину. Места в звуке это не сдвигает,
    // а своей тишины в нём здесь нет.
    let sounding = played[begins.unwrap()..]
        .iter()
        .filter(|sample| **sample != 0.0);
    let sounding: Vec<f32> = sounding.copied().take(run.frames as usize).collect();
    assert_eq!(sounding.len(), run.frames as usize);
    let places = || (first..).zip(sounding.iter().copied());
    let quiet = places().take_while(|(frame, sample)| is_at(*sample, 0.5, *frame));
    let quiet = quiet.count();
    assert!(
        quiet >= 10_000,
        "правка услышана раньше, чем её сделали: {quiet}"
    );
    let glide = (RATE / 200) as usize;
    let mut settled = places().skip(quiet + glide);
    let astray = settled.find(|(frame, sample)| !is_at(*sample, 1.0, *frame));
    assert_eq!(astray, None, "звук сбился с места");
    let report = graph.report();
    assert!(
        report.card_blocks > 0 && report.missed_blocks == 0,
        "{report:?}"
    );
}

/// Пауза, и следующего блока не будет. Замеры последнего поток звука отдаёт сам, а с ними и память: ни новой игры, ни
/// чужой уборки для этого не нужно. После второй паузы — тоже.
#[test]
fn the_last_block_is_cleaned_up_when_the_sound_falls_asleep() {
    let card = StandCard::default();
    let gpu = own_gpu();
    let feed = gpu.watch_lanes(&[Lane::Sound], TimingFeed::USUAL_DEPTH);
    let player = player_on(&card, montage(&gain(gpu.clone()), 50.0));
    let mut told = 0;
    for turn in 1..=2 {
        player.play(1.0);
        wait_for(|| {
            let run = player.card_report().run;
            run.filter(|run| run.start == turn && run.frames > 2_000)
        });
        player.pause();
        // Поток звука ещё мог доделывать кусок, начатый до паузы: сверяемся, пока не сойдётся.
        wait_for(|| {
            told += feed.take().timings.len() as u64;
            let sent = gpu.progress(Lane::Sound).unwrap().sent;
            (sent > 0 && told == sent).then_some(())
        });
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}
