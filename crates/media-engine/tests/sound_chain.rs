//! Правка доходит до звуковой карты, и журнал это доказывает: от версии документа цепочка ведёт через план проигрывателя до
//! первого куска, отданного карте. Карта подставная, динамиков человека проверка не трогает. Отдельная программа: журнал у
//! процесса один на всех.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{black_box, check_against_the_document, montage, plain};
use media_engine::{
    playback::{
        Programme,
        stand::{StandCard, player_on, wait_for},
    },
    test_support::CANVAS,
};
use recorder::{Arrival, FlightRecorder};
use std::{num::NonZeroUsize, sync::Arc, time::Duration};
use trace::{Id, Level, PlanTrace, RevisionId};

/// До чего дошла правка: те концы пути, которыми кончается звук.
fn heard(flight: &FlightRecorder, revision: RevisionId) -> Vec<Arrival> {
    let story = flight.remembered(Duration::from_secs(600)).unwrap();
    check_against_the_document(&story);
    let about = Id::from(revision);
    let most = NonZeroUsize::new(1000).unwrap();
    story.chain(about, &["sound.handed"], most).arrivals
}

#[test]
fn a_chain_leads_from_an_edit_to_the_sound_card() {
    let flight = black_box(Level::Events);
    let card = StandCard::default();
    let player = player_on(&card, montage(vec![plain(1, 0.0, 6.0)]));
    player.play(1.0);
    wait_for(|| (card.times_opened() > 0).then_some(()));

    // Правка во время игры: тот же ход, каким окно отдаёт проигрывателю новую версию монтажа.
    let edited = Arc::new(montage(vec![plain(1, 0.0, 5.0)]));
    let revision = RevisionId::new(7);
    let plan = PlanTrace::fresh().caused_by(revision);
    player.set_content(Programme::from(edited).planned(plan), CANVAS);
    let arrived = wait_for(|| heard(&flight, revision).pop());
    assert_eq!(arrived.by, "sound.handed");
    assert_eq!(arrived.id.0, Id::from(plan.plan));
    // Версию, которой никто не отдавал проигрывателю, звук не слышал.
    assert!(heard(&flight, RevisionId::new(8)).is_empty());
}
