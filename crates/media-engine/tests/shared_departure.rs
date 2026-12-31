//! Блоки графов разных клипов едут к видеокарте одной отправкой. По журналу обязано быть видно, чья она и кто её ждал:
//! сама отправка — часть куска звука, а каждый блок — часть своего клипа. Отдельная программа: журнал у процесса один.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{black_box, check_against_the_document, montage, plain, play_until};
use media_engine::{
    audio::{GraphSettings, SoundWorkshop, TrackGraph},
    test_support::*,
    timeline::AudioEffect,
};
use recorder::{Entry, Story};
use sound::{Graph, Link, NodeKey, Origin, Passage, Score, built_in_node};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use trace::{Id, Level, Number};

fn named<'a>(story: &'a Story, name: &'a str) -> impl Iterator<Item = &'a Entry> {
    let entries = story.entries().iter();
    entries.filter(move |entry| entry.name() == name)
}

fn jobs(ids: impl Iterator<Item = Id>) -> impl Iterator<Item = Id> {
    ids.filter(|id| matches!(id, Id::Job(_)))
}

fn submission(ids: impl Iterator<Item = Id>) -> Option<Id> {
    let mut submissions = ids.filter(|id| matches!(id, Id::Submission(_)));
    let only = submissions.next();
    assert_eq!(submissions.next(), None, "отправка у блока одна");
    only
}

#[test]
fn a_shared_departure_belongs_to_the_piece_and_its_blocks_to_their_clips() {
    let gpu = gpu();
    let key = NodeKey(1);
    let louder = built_in_node(sound::Id::new("gain").unwrap()).unwrap();
    let graph = Graph {
        nodes: vec![(key, louder.clone())],
        links: vec![Link {
            from: Origin::Entry,
            to: key,
            port: sound::Id::new("input").unwrap(),
            passage: Passage::Instant,
        }],
        exit: key,
    };
    // Сроки щедрые: на программной видеокарте блок обязан дождаться ответа.
    let mut settings = GraphSettings::default();
    settings.live.patience = Duration::from_secs(1);
    settings.live.start_patience = Duration::from_secs(10);
    let ahead = i64::from(settings.live.blocks_ahead);
    let workshop = SoundWorkshop::on_card(gpu.clone(), settings);
    let tone = media(
        "story-tone.wav",
        "-f lavfi -i sine=f=300:r=48000:d=6 -ac 2 -c:a pcm_s16le",
    );
    let mut montage = montage(vec![plain(1, 0.0, 3.0)]);
    montage.audio_clips = [7, 8]
        .map(|id| {
            let show = TrackGraph::new(workshop.prepare(&graph).unwrap(), Score::default());
            let mut clip = audio_clip(id, tone.clone(), 0.0, 3.0, 0.0);
            clip.effects = vec![AudioEffect::Graph(show.unwrap())].into();
            clip
        })
        .into();
    let flight = black_box(Level::Telemetry);
    drop(play_until(&gpu, montage, 1.0));
    let story = flight.remembered(Duration::from_secs(600)).unwrap();
    check_against_the_document(&story);

    // Части куска и клипа пишут о номере, который целое называет причиной.
    let pieces: BTreeSet<Id> = named(&story, "sound.block")
        .flat_map(|piece| jobs(piece.causes()))
        .collect();
    let mut clips: BTreeMap<Id, i64> = BTreeMap::new();
    for clip in named(&story, "sound.clip") {
        let Some(Number::Whole(number)) = clip.value("clip").map(|value| value.number) else {
            continue;
        };
        clips.extend(jobs(clip.causes()).map(|inside| (inside, number)));
    }
    let mut riders: BTreeMap<Id, BTreeSet<i64>> = BTreeMap::new();
    let mut most_ready = 0;
    for block in named(&story, "sound.graph.block") {
        // Сколько следующих блоков к этому мигу уже досчитано: запас, по которому судят, успевает ли видеокарта.
        let Some(Number::Whole(ready)) = block.value("ready").map(|value| value.number) else {
            panic!("блок знает, сколько готово впереди: {block:?}");
        };
        assert!((0..=ahead).contains(&ready), "{ready} из {ahead}");
        most_ready = most_ready.max(ready);
        let clip = jobs(block.subjects()).find_map(|job| clips.get(&job));
        let voyage = submission(block.causes()).expect("блок знает свою отправку");
        riders
            .entry(voyage)
            .or_default()
            .insert(*clip.expect("блок знает свой клип"));
    }
    assert!(most_ready > 0, "свободная видеокарта держит блоки впереди");
    let mut shared = 0;
    for departure in named(&story, "sound.graph.departed") {
        let number = submission(departure.subjects()).expect("у отправки есть номер");
        let sent = named(&story, "card.submit").any(|entry| entry.is_about(number));
        assert!(sent, "видеокарта рассказывает о той же отправке");
        let owners: Vec<Id> = jobs(departure.subjects()).collect();
        let is_of_the_piece = owners.iter().any(|job| pieces.contains(job));
        if riders.get(&number).is_some_and(|clips| clips.len() == 2) && is_of_the_piece {
            shared += 1;
        }
    }
    assert!(shared > 10, "общих отправок куска: {shared}, {riders:?}");
}
