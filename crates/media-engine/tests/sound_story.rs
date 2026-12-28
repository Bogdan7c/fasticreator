//! Что журнал рассказывает о звуковой карте на одном уровне событий: пропала, замолчала, вернулась, пожаловалась.
//! Карта подставная, динамиков человека проверка не трогает. Отдельная программа: журнал у процесса один на всех.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{black_box, check_against_the_document, montage, plain};
use cpal::ErrorKind;
use media_engine::{
    export::{Container, ExportSettings, SoundTrack, VideoCodec, export},
    playback::stand::{StandCard, player_on, wait_for},
    test_support::*,
};
use recorder::{FlightRecorder, Story};
use std::{sync::atomic::AtomicBool, time::Duration};
use trace::{Id, Level, Number};

fn story(flight: &FlightRecorder) -> Story {
    let story = flight.remembered(Duration::from_secs(600)).unwrap();
    check_against_the_document(&story);
    story
}

/// Число `value` каждого события с этим именем.
fn told(story: &Story, name: &str, value: &str) -> Vec<i64> {
    let entries = story.entries().iter().filter(|entry| entry.name() == name);
    let numbers = entries.map(|entry| {
        let known = entry.value(value);
        let known = known.unwrap_or_else(|| panic!("{name}: числа {value} нет"));
        match known.number {
            Number::Whole(number) => number,
            Number::Real(number) => number as i64,
        }
    });
    numbers.collect()
}

fn count(story: &Story, name: &str) -> usize {
    let entries = story.entries().iter();
    entries.filter(|entry| entry.name() == name).count()
}

#[test]
fn every_trouble_of_the_sound_card_is_told_once() {
    let flight = black_box(Level::Events);
    let card = StandCard::default();
    let player = player_on(&card, montage(vec![plain(1, 0.0, 6.0)]));
    let has_told = |name: &str, times: usize| {
        wait_for(|| (count(&story(&flight), name) >= times).then_some(()));
    };
    player.play(1.0);
    has_told("sound.card.opened", 1);
    assert_eq!(told(&story(&flight), "sound.card.opened", "rate"), [48_000]);

    for (trouble, name) in [
        (ErrorKind::Xrun, "sound.xrun"),
        (ErrorKind::DeviceChanged, "sound.card.rerouted"),
        (ErrorKind::RealtimeDenied, "sound.card.realtime_denied"),
    ] {
        card.complain(trouble);
        has_told(name, 1);
    }

    // Вынули и вернули: пока карты нет, открыть её пробуют раз за разом, а говорят о пропаже однажды.
    card.unplug();
    has_told("sound.card.lost", 1);
    let opened = card.times_opened();
    wait_for(|| (card.times_opened() > opened).then_some(()));
    card.plug_back();
    has_told("sound.card.returned", 1);
    // Молчащая карта сама о себе не сообщит ничего.
    card.freeze();
    has_told("sound.card.lost", 2);
    has_told("sound.card.returned", 2);
    drop(player);

    let story = story(&flight);
    assert_eq!(told(&story, "sound.card.lost", "why"), [1, 2]);
    assert_eq!(told(&story, "sound.xrun", "times"), [1]);
    assert_eq!(told(&story, "sound.card.rerouted", "times"), [1]);
    assert_eq!(count(&story, "sound.card.realtime_denied"), 1);

    // На этом уровне длительностей нет, и чёрный ящик не выдаёт догадку за причину.
    let ordered = story
        .entries()
        .iter()
        .find(|entry| entry.name() == "playback.frame.ordered");
    let frame = ordered.unwrap().subjects().next().unwrap();
    let explanation = story.explain(frame);
    assert!(!explanation.is_certain() && explanation.delays.is_empty());
    assert!(!explanation.blind.is_empty());

    an_export_that_failed_says_why(&flight);
}

/// Экспорт, которому отказали сразу: начало и конец связаны одной работой, а вместо слов — код.
fn an_export_that_failed_says_why(flight: &FlightRecorder) {
    let settings = ExportSettings {
        publishing: Default::default(),
        path: std::env::temp_dir().join("fasticreator-never-written.mp4"),
        range: range(0.0, 0.0),
        size: CANVAS,
        frame_rate: montage(Vec::new()).frame_rate,
        container: Container::Mp4,
        codec: VideoCodec::H264,
        video_bit_rate: 1_000_000,
        sound: SoundTrack::None,
    };
    let cancel = AtomicBool::new(false);
    let outcome = export(
        &gpu(),
        &montage(Vec::new()),
        &settings,
        &cancel,
        &mut |_| {},
    );
    assert!(outcome.is_err());
    let story = story(flight);
    assert_eq!(
        told(&story, "export.failed", "code"),
        [10],
        "негодная просьба"
    );
    let job = |name: &str| -> Id {
        let mut entries = story.entries().iter();
        let entry = entries.find(|entry| entry.name() == name).unwrap();
        entry.subjects().next().unwrap()
    };
    assert_eq!(job("export.started"), job("export.failed"));
}
