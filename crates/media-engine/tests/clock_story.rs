//! Часы звука разом ушли вперёд и унесли кадры. Рисовать их было некогда, и винить в этом некого. Карта подставная, динамиков человека проверка
//! не трогает. Отдельная программа: журнал у процесса один на всех.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Scene, black_box, describe, montage, named, plain, whole};
use media_engine::playback::{
    Player,
    stand::{StandCard, player_on, ramp_montage, wait_for},
};
use std::time::Duration;
use trace::Level;

/// Число `why` из `docs/core/events.md`.
const CLOCK_WENT_AHEAD: i64 = 5;

/// Забирает у проигрывателя столько новых кадров, как это делает окно.
fn show(player: &Player, frames: usize) {
    let mut shown = 0;
    wait_for(|| {
        shown += usize::from(player.poll().frame.is_some());
        (shown >= frames).then_some(())
    });
}

#[test]
fn frames_carried_away_by_the_clock_are_nobodys_fault() {
    let flight = black_box(Level::Telemetry);
    let card = StandCard::default();
    card.delay_by(Duration::from_millis(600));
    let mut music = montage(vec![plain(1, 0.0, 6.0)]);
    music.audio_clips = ramp_montage().audio_clips;
    let scene = Scene::begin(&flight);
    let player = player_on(&card, music);
    player.play(1.0);
    show(&player, 10);
    card.delay_by(Duration::ZERO);
    show(&player, 20);
    let story = scene.story(player);
    let lost = named(&story, "playback.frame.skipped");
    let lost = lost.filter(|entry| whole(entry, "why") == CLOCK_WENT_AHEAD);
    let lost = lost.max_by_key(|entry| whole(entry, "frames"));
    let lost = lost.expect("часы унесли кадры");
    assert!(whole(lost, "frames") > 5, "{lost:?}");
    // О каком кадре запись, видно по-прежнему, а время, которое ушло на него самого, ни при чём: взялись за него уже после.
    assert_eq!(lost.subjects().count(), 1);
    let explanation = story.explain(lost.id);
    let words = describe(&explanation);
    assert!(
        explanation.delays.is_empty() && !explanation.is_certain(),
        "{words}"
    );
    let mut points = explanation.points.iter();
    assert!(
        points.any(|entry| entry.name() == "synchronization.clock_ahead"),
        "{words}"
    );
}
