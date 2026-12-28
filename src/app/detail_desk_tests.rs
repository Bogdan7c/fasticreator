//! Прибавление деталей в настоящем окне: включить, выбрать размер и качество, узнать время, дождаться и передумать.
use super::super::{editing_tests::Window, smooth_desk::tests as smooth};
use crate::{
    cache_making::{CacheEvent, CacheTask, Stop},
    model::{
        detail::{DetailCare, DetailQuality, DetailSize},
        ids::ClipId,
        settings::FrameSize,
    },
    test_support::TempDir,
    workspace::DetailSettings,
};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use media_engine::detail::{self, DetailPart};
use std::time::Duration;

fn opened(folder: &TempDir) -> (Window, ClipId) {
    settled(folder, smooth::opened(folder, 0.5))
}

fn settled(folder: &TempDir, (mut window, clip): (Window, ClipId)) -> (Window, ClipId) {
    let playback = &mut window.app().playback;
    playback.keep_clean_footage_in(folder.path().join("clean"));
    playback.keep_detailed_footage_in(folder.path().join("detail"));
    window.settle();
    // Файл сначала взвешивают ради лёгких копий: проверка начинается, когда это позади.
    smooth::wait(&mut window);
    finish(&mut window, Ok(()));
    (window, clip)
}

fn toggle(window: &mut Window, label: &str) {
    let find = |window: &Window| {
        let switch = window.harness.get_by_role_and_label(Role::CheckBox, label);
        switch.scroll_to_me();
        switch.rect().center()
    };
    find(window);
    window.settle();
    window.settle();
    let place = find(window);
    window.click_at(place, egui::PointerButton::Primary, egui::Modifiers::NONE);
    window.settle();
}

/// Последний кусок, которому попросили прибавить деталей.
fn ordered(window: &mut Window) -> Option<DetailPart> {
    let maker = window.app().fake_cache_maker.state();
    maker.started.iter().rev().find_map(|task| match task {
        CacheTask::Detail { part, .. } => Some(part.clone()),
        _ => None,
    })
}

fn is_cleaning(window: &mut Window) -> bool {
    let maker = window.app().fake_cache_maker.state();
    matches!(maker.started.last(), Some(CacheTask::Clean { .. }))
}

fn finish(window: &mut Window, outcome: Result<(), Stop>) {
    window.app().fake_cache_maker.state().events = vec![CacheEvent::Ended(outcome)];
    window.settle();
}

fn care(window: &Window, clip: ClipId) -> DetailCare {
    let document = window.harness.state().document();
    document.clip(clip).unwrap().style().detail
}

#[test]
fn detail_waits_for_clean_footage_and_smooth_frames_wait_for_detail() {
    let folder = TempDir::new("detail-desk");
    let (mut window, clip) = opened(&folder);
    toggle(&mut window, "Remove noise");
    toggle(&mut window, "Restore detail");
    window.click("Smooth");
    assert_eq!(care(&window, clip).strength, 100);
    smooth::wait(&mut window);
    assert!(is_cleaning(&mut window), "сначала шум");
    assert!(ordered(&mut window).is_none());

    let maker = window.app().fake_cache_maker.state();
    let Some(CacheTask::Clean { part, .. }) = maker.started.last().cloned() else {
        unreachable!("проверено строкой выше")
    };
    drop(maker);
    let clean = window.app().playback.shelves().clean.clone();
    clean.keep_unmade(&part).unwrap();
    finish(&mut window, Ok(()));
    smooth::wait(&mut window);
    let part = ordered(&mut window).expect("чистое готово, пора прибавлять детали");
    assert_eq!(part.look.clean.unwrap().percent, 100);
    assert!(smooth::ordered(&mut window).is_none(), "рисуют последними");

    // Все куски клипа на месте — и кадры рисуют уже по подробному.
    let shelf = window.app().playback.shelves().detail.clone();
    let desk = &window.app().detail;
    for part in desk.parts_of(clip).unwrap().to_vec() {
        shelf.keep_unmade(&part).unwrap();
    }
    finish(&mut window, Ok(()));
    smooth::wait(&mut window);
    let drawn = smooth::ordered(&mut window).expect("теперь можно рисовать");
    assert!(drawn.retouch.detail.is_some() && drawn.retouch.clean.is_some());
}

#[test]
fn size_and_quality_of_the_clip_reach_the_maker() {
    let folder = TempDir::new("detail-choice");
    let (mut window, clip) = opened(&folder);
    let settings = DetailSettings {
        strength: 60,
        calm: 0,
        longest: 1920,
        size: detail::DetailSize::Same,
        ..DetailSettings::default()
    };
    window.app().change_settings(|own| own.detail = settings);
    window.settle();
    toggle(&mut window, "Restore detail");
    let started = care(&window, clip);
    assert_eq!((started.strength, started.size), (60, DetailSize::Same));
    window.click("4x");
    window.click("Best");
    let chosen = care(&window, clip);
    assert_eq!(chosen.size, DetailSize::Quadruple);
    assert_eq!(chosen.quality, DetailQuality::Best);
    assert_eq!(chosen.strength, 60, "выбор размера силу не трогает");
    smooth::wait(&mut window);
    let look = ordered(&mut window).unwrap().look;
    assert_eq!(look.size, detail::DetailSize::Quadruple);
    assert_eq!(look.quality, detail::DetailQuality::Best);
    assert_eq!((look.calm, look.longest), (0, 1920));
    toggle(&mut window, "Restore detail");
    assert!(!care(&window, clip).is_on());
}

/// Сколько ждать точную сеть, видно до того, как её включили.
#[test]
fn the_wait_for_the_best_quality_is_told_before_it_is_chosen() {
    let folder = TempDir::new("detail-wait");
    let size = FrameSize::new(1280, 720).unwrap();
    let file = smooth::opened_file(&folder, 0.5, Some(size));
    let (mut window, _) = settled(&folder, file);
    toggle(&mut window, "Restore detail");
    let told = |window: &Window| {
        let label = window.harness.query_by_label_contains("Best would take");
        label.is_some()
    };
    assert!(!told(&window), "скорость карты ещё не мерили");
    window
        .app()
        .detail_wait
        .learn_for_test(1.0, Duration::from_secs(600));
    window.settle();
    assert!(told(&window));
    window.click("Best");
    assert!(!told(&window), "уже выбрано");
}

#[test]
fn a_file_that_cannot_be_enlarged_says_so_and_does_not_stop_the_rest() {
    let folder = TempDir::new("detail-failed");
    let (mut window, _) = opened(&folder);
    toggle(&mut window, "Restore detail");
    window.click("Smooth");
    smooth::wait(&mut window);
    assert!(ordered(&mut window).is_some());
    finish(&mut window, Err(Stop::from("Broken".to_owned())));
    window
        .harness
        .get_by_label("Detail cannot be restored in this file.");
    // После неудачи формат записи проверяют заново.
    finish(&mut window, Ok(()));
    smooth::wait(&mut window);
    assert!(
        smooth::ordered(&mut window).is_some(),
        "плавность не ждёт вечно"
    );
}
