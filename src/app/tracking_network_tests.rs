//! Нейросеть для слежения в настоящем окне: предложение, скачивание и заказ с её помощью.
use super::{
    super::{editing_tests::Window, tracking_desk::tests as tracking},
    *,
};
use crate::{engine::models::fake::FakeModels, workspace::tracking::NetworkUse};
use egui_kittest::kittest::{By, Queryable as _};
use media_engine::tracking::{LookPace, TrackOrder};
use model_store::{Presence, StoreError};
use std::num::NonZeroU32;

const MODEL: &str = "edgetam";
const SURFACES: &str = "da3-base";
const OFFER: &str = "finds the object again after it was hidden";

fn is_shown(window: &Window, text: &str) -> bool {
    let text = By::new().label_contains(text);
    window.harness.query(text).is_some()
}

fn opened() -> (Window, FakeModels) {
    let (mut window, _) = tracking::opened();
    let models = window.app().fake_models.clone();
    (window, models)
}

/// Обводит предмет и отдаёт заказ, который ушёл движку.
fn order(window: &mut Window) -> TrackOrder {
    window.click("Track an object");
    tracking::draw_box(window);
    let state = window.app().fake_tracker.state();
    let order = state.orders.values().next_back();
    order.expect("заказ сделан").clone()
}

fn five() -> LookPace {
    LookPace::Every(NonZeroU32::new(5).unwrap())
}

#[test]
fn the_downloaded_network_helps_the_next_search() {
    let (mut window, models) = opened();
    assert!(is_shown(&window, OFFER) && is_shown(&window, "(597 MB)"));
    // Сама программа ничего не качает, а искать можно и без сети.
    assert!(models.download().is_none());
    assert_eq!(order(&mut window).recognition, None);

    window.click("Download");
    let download = models.download().expect("скачивание началось");
    download.lock().unwrap().progress = (23_000_000, 56_000_000);
    window.settle();
    assert!(is_shown(&window, "Downloading… 23 MB of 598 MB"));
    assert!(!is_shown(&window, OFFER));

    models.put(MODEL, Presence::Ready);
    download.lock().unwrap().outcome = Some(Ok(()));
    window.settle();
    // Следом сама идёт сеть, которая видит поверхности: для человека это одно скачивание.
    let download = models.download().expect("взялись за вторую");
    download.lock().unwrap().progress = (40_000_000, 541_518_028);
    window.settle();
    assert!(is_shown(&window, "Downloading… 96 MB of 597 MB"));
    models.put(SURFACES, Presence::Ready);
    download.lock().unwrap().outcome = Some(Ok(()));
    window.settle();
    drop(download);
    assert!(models.download().is_none());
    assert!(!is_shown(&window, "Downloading") && !is_shown(&window, OFFER));
    let recognition = order(&mut window).recognition.expect("сеть скачана");
    assert_eq!(recognition.model.file_name().unwrap(), MODEL);
    assert_eq!(recognition.pace, five());
}

#[test]
fn a_download_can_be_stopped_resumed_and_can_fail() {
    let (mut window, models) = opened();
    window.click("Download");
    models.put(MODEL, Presence::Partial { bytes: 26_000_000 });
    window.click("Stop download");
    assert!(models.download().is_none(), "скачивание осталось жить");
    assert!(is_shown(&window, "(571 MB)"));

    window.click("Resume download");
    let download = models.download().expect("скачивание продолжилось");
    let failure = StoreError::Network {
        file: "model".into(),
        reason: "timeout".into(),
    };
    download.lock().unwrap().outcome = Some(Err(failure));
    window.settle();
    assert!(is_shown(&window, "check the internet connection"));
    window.click("Resume download");
    assert!(models.download().is_some());
    assert!(!is_shown(&window, "check the internet connection"));
}

/// Модель удалили мимо программы: поиск идёт без неё, а панель предлагает скачать снова.
#[test]
fn a_model_deleted_by_hand_does_not_break_the_search() {
    let (mut window, models) = opened();
    models.put(SURFACES, Presence::Ready);
    models.put(MODEL, Presence::Ready);
    assert!(order(&mut window).recognition.is_some());
    models.put(MODEL, Presence::Absent);
    assert_eq!(order(&mut window).recognition, None);
    window.settle();
    assert!(is_shown(&window, OFFER));
}

#[test]
fn the_settings_file_decides_how_often_the_network_looks() {
    let models = FakeModels::default();
    models.put(MODEL, Presence::Ready);
    // Имени из чужой версии программы в каталоге может не быть: берётся первая модель.
    let mut network = TrackingNetwork::new(
        Box::new(models.clone()),
        &TrackingSettings {
            model: Some("unknown".into()),
            ..Default::default()
        },
    );
    let mut pace = |network_use| {
        let settings = TrackingSettings {
            network: network_use,
            ..Default::default()
        };
        network.recognition(&settings).map(|it| it.pace)
    };
    assert_eq!(pace(NetworkUse::Regular), Some(five()));
    let every_frame = LookPace::Every(NonZeroU32::MIN);
    assert_eq!(pace(NetworkUse::EveryFrame), Some(every_frame));
    assert_eq!(pace(NetworkUse::WhenInDoubt), Some(LookPace::WhenInDoubt));
    assert_eq!(pace(NetworkUse::Off), None);

    // Выключенную сеть и скачивать не предлагают.
    models.put(MODEL, Presence::Absent);
    network.look_at_disk();
    let off = TrackingSettings {
        network: NetworkUse::Off,
        ..Default::default()
    };
    assert_eq!(network.view(&off), NetworkView::Settled);
    let view = network.view(&TrackingSettings::default());
    assert!(matches!(view, NetworkView::Missing { .. }));
}
