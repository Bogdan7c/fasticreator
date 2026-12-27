//! Заминка на экране доходит до журнала с длиной и причиной: настоящий проигрыватель, всё настоящее, кроме звуковой
//! карты. Отдельная программа: журнал у процесса один на всех.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::*;
use media_engine::{
    playback::{
        Player,
        stand::{StandCard, player_of},
    },
    test_support::{gpu, seconds},
};
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use trace::Level;

/// Столько стояла замороженная программа в настоящей проверке.
const FREEZE: Duration = Duration::from_millis(350);
/// Окно приходит за кадром с частотой экрана.
const REFRESH: Duration = Duration::from_millis(16);
/// Сколько игры между заминками, чтобы они не слиплись.
const CALM: f64 = 0.8;

/// Забирает кадры, как это делает окно, ещё `length` секунд монтажа.
fn follow(player: &Player, length: f64) {
    let until = player.poll().position.saturating_add(seconds(length));
    let deadline = Instant::now() + PATIENCE;
    while player.poll().position < until {
        assert!(Instant::now() < deadline, "игра стоит на месте");
        thread::sleep(REFRESH);
    }
}

#[test]
fn a_frozen_program_a_lost_window_and_a_silent_card_are_each_told() {
    // Подробность «события»: так редактор пишет по умолчанию.
    let flight = black_box(Level::Events);
    let card = StandCard::default();
    let mut film = montage(vec![plain(1, 0.0, 30.0)]);
    film.duration = seconds(30.0);
    let player = player_of(&card, gpu(), film, Arc::new(|| {}));
    player.play(1.0);
    follow(&player, CALM);

    // Замерло всё: карта не просит звука, окно не приходит. Карта просыпается раньше окна, как в настоящем журнале.
    card.stall(FREEZE);
    thread::sleep(FREEZE + 3 * REFRESH);
    follow(&player, CALM);
    // Только окно.
    thread::sleep(FREEZE);
    follow(&player, CALM);
    // Только звук: окно всё это время приходит.
    card.stall(FREEZE);
    follow(&player, CALM + FREEZE.as_secs_f64());
    // Прыжок человека — не заминка.
    player.seek(seconds(15.0));
    follow(&player, CALM);

    let story = flight.remembered(Duration::from_secs(60)).unwrap();
    check_against_the_document(&story);
    let told: Vec<(i64, Duration)> = named(&story, "playback.stumbled")
        .map(|entry| {
            let by = Duration::from_nanos(whole(entry, "by").unsigned_abs());
            (whole(entry, "why"), by)
        })
        // Занятая проверками машина может запнуться и сама, но не на треть секунды.
        .filter(|(_, by)| *by >= FREEZE / 2)
        .collect();
    let why: Vec<i64> = told.iter().map(|(why, _)| *why).collect();
    // 5 — стояло всё, 2 — окно, 4 — звук.
    assert_eq!(why, [5, 2, 4], "{told:?}");
    for (_, by) in &told {
        // Сверху предела нет: занятая соседями машина просыпается, когда может.
        assert!(*by + 6 * REFRESH >= FREEZE, "{told:?}");
    }
}
