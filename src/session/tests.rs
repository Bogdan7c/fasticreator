//! Настройки сессии и её сторож.
use super::*;
use crate::model::{
    fixtures::{Fixture, FixtureId},
    project::Place,
    time::Time,
};
use kernel::Package;
use std::{sync::mpsc, time::Duration};

/// Дольше этого новость до окна не идёт: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

fn host() -> Host {
    let film = Fixture::load(FixtureId::MixedMedia).into_project();
    open(film, &ClientSettings::default(), HistoryLimits::default()).unwrap()
}

/// Правку делает не окно, а окно всё равно просят перерисоваться: без этого чужая работа появилась бы на экране только
/// вместе с движением мыши.
#[test]
fn someone_elses_edit_wakes_the_window() {
    let host = host();
    let window = connect_window(&host.session()).unwrap();
    let other = connect_window(&host.session()).unwrap();
    let (woken, wakes) = mpsc::channel();
    let keeper = Keeper::start(host.clone(), window.ear, move || {
        let _ = woken.send(());
    })
    .unwrap();
    let marker = crate::editor::EditorCommand::AddMarker {
        at: Time::try_from_secs_f64(1.0).unwrap(),
    };
    let place = Package::at(Place::MAIN);
    let taking = |batch: &mut crate::editor::Batch| batch.take(marker.clone()).map(drop);
    host.session().run(other.link, &place, taking).unwrap();
    wakes.recv_timeout(PATIENCE).unwrap();
    // Конец сторожа — конец его потоков: иначе проверка повисла бы здесь. Окно они больше не будят и не держат.
    drop(keeper);
    // Правка могла прозвенеть не один раз, поэтому прежние звонки сперва вычитывают.
    while wakes.try_recv().is_ok() {}
    assert_eq!(wakes.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}

/// Нелепое число из файла прижато к краю, а не принято на веру и не роняет программу.
#[test]
fn silly_limits_from_the_file_are_clamped() {
    let zero: ClientSettings = toml::from_str("attempts = 0\nevents_waiting = 0").unwrap();
    assert_eq!(zero.of_session().attempts.get(), 1);
    assert_eq!(zero.of_clients().events.waiting.get(), 64);
    let huge: ClientSettings = toml::from_str("commands_in_edit = 4294967295").unwrap();
    assert_eq!(huge.of_session().commands_in_edit, 1_000_000);
    assert!(!huge.is_usual());
    assert!(toml::from_str::<ClientSettings>("guest = 1").is_err());
}
