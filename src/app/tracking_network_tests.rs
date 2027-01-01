//! Нейросеть для слежения в настоящем окне: предложение, скачивание и заказ с её помощью.
use super::{
    super::{
        editing_tests::{PATIENCE, Window},
        tracking_desk::tests as tracking,
    },
    *,
};
use crate::{
    engine::models::{chosen, fake::FakeModels},
    model::project::Project,
    session::works::ModelShelf,
    ui::inspector::TrackRequest,
    workspace::tracking::NetworkUse,
};
use egui_kittest::kittest::{By, Queryable as _};
use media_engine::tracking::{LookPace, TrackOrder};
use model_store::{Presence, StoreError};
use std::{
    num::NonZeroU32,
    time::{Duration, Instant},
};

const MODEL: &str = "edgetam";
const SURFACES: &str = "da3-base";
const OFFER: &str = "finds the object again after it was hidden";
const FAILED: &str = "check the internet connection";

fn network_failure() -> StoreError {
    StoreError::Network {
        file: "model".into(),
        reason: "timeout".into(),
    }
}

fn is_shown(window: &Window, text: &str) -> bool {
    let text = By::new().label_contains(text);
    window.harness.query(text).is_some()
}

fn waits_for(window: &mut Window, text: &str) {
    window.wait_until(text, |window| is_shown(window, text));
}

fn opened() -> (Window, FakeModels) {
    let (mut window, _) = tracking::opened();
    let models = window.app().fake_models.clone();
    (window, models)
}

/// Обводит предмет и отдаёт заказ, который ушёл движку. Сам поиск тут же бросают: сеть у программы одна, и следующий ждал бы его конца.
fn order(window: &mut Window) -> TrackOrder {
    window.click("Track an object");
    tracking::draw_box(window);
    stopped(window)
}

fn stopped(window: &mut Window) -> TrackOrder {
    let order = tracking::ordered(window);
    let number = window.app().state.track_tool.searches[0].number;
    window
        .app()
        .follow_track_request(TrackRequest::Cancel(number));
    tracking::wait_for_rest(window);
    order
}

fn five() -> LookPace {
    LookPace::Every(NonZeroU32::new(5).unwrap())
}

#[test]
fn the_downloaded_network_helps_the_next_search() {
    let (mut window, models) = opened();
    assert!(is_shown(&window, OFFER) && is_shown(&window, "(597 MB)"));
    // Сама программа ничего не качает, а искать можно и без сети.
    assert!(models.started().is_empty());
    assert_eq!(order(&mut window).recognition, None);

    window.click("Download");
    models.bring(MODEL, 23_000_000);
    waits_for(&mut window, "Downloading… 23 MB of 597 MB");
    assert!(!is_shown(&window, OFFER));

    // Следом сама идёт сеть, которая видит поверхности: для человека это одно скачивание.
    models.finish(MODEL, Ok(()));
    models.bring(SURFACES, 40_000_000);
    waits_for(&mut window, "Downloading… 96 MB of 597 MB");
    models.finish(SURFACES, Ok(()));
    window.wait_until("скачивание кончилось", |window| {
        !is_shown(window, "Downloading")
    });
    assert_eq!(models.started(), [MODEL, SURFACES]);
    assert!(!is_shown(&window, OFFER));
    let recognition = order(&mut window).recognition.expect("сеть скачана");
    assert_eq!(recognition.model.file_name().unwrap(), MODEL);
    assert_eq!(recognition.pace, five());
}

#[test]
fn a_download_can_be_stopped_resumed_and_can_fail() {
    let (mut window, models) = opened();
    window.click("Download");
    models.wait_for(MODEL);
    models.put(MODEL, Presence::Partial { bytes: 26_000_000 });
    window.click("Stop download");
    models.wait_for_quiet();
    // Сколько осталось, после брошенного скачивания известно только диску: смотрит на него свой поток, и окно узнаёт об этом позже.
    waits_for(&mut window, "(571 MB)");

    window.click("Resume download");
    models.finish(MODEL, Err(network_failure()));
    waits_for(&mut window, FAILED);
    window.click("Resume download");
    models.wait_for(MODEL);
    assert!(!is_shown(&window, FAILED));
}

/// Скачивание оборвалось, а курсор так и лежит там, где нажали «Download»: строка хода сменяется отказом с кнопкой, и всё ниже съезжает.
/// Инспектор от этого не прыгает: кнопка сразу там, где останется, и щелчок по ней не пропадает.
#[test]
fn a_failed_download_does_not_jolt_the_inspector() {
    let (mut window, models) = opened();
    window.click("Download");
    waits_for(&mut window, "Downloading");
    models.finish(MODEL, Err(network_failure()));
    // По одному кадру: первый же, где отказ виден, и есть тот, что мог съехать.
    let deadline = Instant::now() + PATIENCE;
    while !is_shown(&window, FAILED) {
        assert!(Instant::now() < deadline, "отказа так и не показали");
        std::thread::sleep(Duration::from_millis(2));
        window.harness.step();
    }
    let button = |window: &Window| window.harness.get_by_label("Download").rect();
    let first = button(&window);
    window.harness.step();
    assert_eq!(button(&window), first);
}

/// Модель удалили мимо программы: поиск идёт без неё, а панель предлагает скачать снова.
#[test]
fn a_model_deleted_by_hand_does_not_break_the_search() {
    let (mut window, models) = opened();
    window.app().puts_model(SURFACES, Presence::Ready);
    window.app().puts_model(MODEL, Presence::Ready);
    assert!(order(&mut window).recognition.is_some());
    models.put(MODEL, Presence::Absent);
    // Окно на диск не ходит: замечает служба, когда человек снова берётся искать.
    window.click("Track an object");
    waits_for(&mut window, OFFER);
    tracking::draw_box(&mut window);
    assert_eq!(stopped(&mut window).recognition, None);
}

#[test]
fn the_settings_file_decides_how_often_the_network_looks() {
    let models = FakeModels::default();
    models.put(MODEL, Presence::Ready);
    // Имени из чужой версии программы в каталоге может не быть: берётся первая модель.
    let shelf = ModelShelf::new(std::sync::Arc::new(models.clone()));
    shelf.look_at_all();
    let mut network = TrackingNetwork::new(
        shelf.known().clone(),
        &TrackingSettings {
            model: Some("unknown".into()),
            ..Default::default()
        },
    );
    let catalogue = shelf.known().catalogue();
    assert_eq!(chosen(&catalogue.tracking, Some("unknown")).id, MODEL);
    let pace = |network_use| {
        let settings = TrackingSettings {
            network: network_use,
            ..Default::default()
        };
        settings.searching().pace
    };
    assert_eq!(pace(NetworkUse::Regular), Some(five()));
    let every_frame = LookPace::Every(NonZeroU32::MIN);
    assert_eq!(pace(NetworkUse::EveryFrame), Some(every_frame));
    assert_eq!(pace(NetworkUse::WhenInDoubt), Some(LookPace::WhenInDoubt));
    assert_eq!(pace(NetworkUse::Off), None);

    // Выключенную сеть и скачивать не предлагают.
    models.put(MODEL, Presence::Absent);
    shelf.look_at_all();
    let off = TrackingSettings {
        network: NetworkUse::Off,
        ..Default::default()
    };
    let window = WindowController::of(Project::new(Default::default()));
    assert_eq!(network.follow(&off, &window), NetworkView::Settled);
    let view = network.follow(&TrackingSettings::default(), &window);
    assert!(matches!(view, NetworkView::Missing { .. }));
}
