//! Прибавление деталей в настоящем окне: включить, выбрать размер и качество, узнать время, дождаться и передумать.
use super::{
    super::{
        cache_stand::{calm, ends, until, working},
        editing_tests::Window,
    },
    smooth_tests::{self as smooth, says},
};
use crate::{
    cache_making::{CacheTask, Stop},
    model::{
        detail::{DetailCare, DetailQuality, DetailSize},
        ids::ClipId,
        settings::FrameSize,
    },
    session::services::ahead::stopwatch::Timing,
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
    calm(&mut window);
    ends(&mut window, Ok(()));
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

/// Ждёт, пока помощник возьмётся прибавлять детали.
fn ordered(window: &mut Window) -> DetailPart {
    working(window, "деталей", |task| match task {
        CacheTask::Detail { part, .. } => Some(part.clone()),
        _ => None,
    })
}

fn is_ordered(window: &mut Window) -> bool {
    let maker = window.app().fake_cache_maker.state();
    let mut started = maker.started.iter();
    started.any(|task| matches!(task, CacheTask::Detail { .. }))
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
    calm(&mut window);
    // Сначала шум.
    let part = working(&mut window, "чистки", |task| match task {
        CacheTask::Clean { part, .. } => Some(part.clone()),
        _ => None,
    });
    assert!(!is_ordered(&mut window));

    let clean = window.app().playback.shelves().clean.clone();
    clean.keep_unmade(&part).unwrap();
    ends(&mut window, Ok(()));
    calm(&mut window);
    let part = ordered(&mut window);
    assert_eq!(part.look.clean.unwrap().percent, 100);
    assert!(!smooth::is_ordered(&mut window), "рисуют последними");

    // Все куски клипа на месте — и кадры рисуют уже по подробному.
    let shelf = window.app().playback.shelves().detail.clone();
    shelf.keep_unmade(&part).unwrap();
    ends(&mut window, Ok(()));
    calm(&mut window);
    let other = ordered(&mut window);
    assert_ne!(other, part);
    shelf.keep_unmade(&other).unwrap();
    ends(&mut window, Ok(()));
    calm(&mut window);
    let drawn = smooth::ordered(&mut window);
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
    calm(&mut window);
    let look = ordered(&mut window).look;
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
    let timing = Timing {
        start: Duration::ZERO,
        work: Duration::from_secs(600),
    };
    let known = window.app().engine_ports.ahead().detail_pace.clone();
    known.guess(1.0, timing);
    until(&mut window, "обещания", |window| told(window));
    window.click("Best");
    assert!(!told(&window), "уже выбрано");
}

#[test]
fn a_file_that_cannot_be_enlarged_says_so_and_does_not_stop_the_rest() {
    let folder = TempDir::new("detail-failed");
    let (mut window, _) = opened(&folder);
    toggle(&mut window, "Restore detail");
    window.click("Smooth");
    calm(&mut window);
    let first = ordered(&mut window);
    ends(&mut window, Err(Stop::from("Broken".to_owned())));
    // После неудачи формат записи проверяют заново.
    ends(&mut window, Ok(()));
    calm(&mut window);
    // Не вышел один кусок, и о соседнем это ничего не говорит: пробуют и его.
    let second = ordered(&mut window);
    assert_ne!(first.number, second.number);
    ends(&mut window, Err(Stop::from("Broken".to_owned())));
    says(&mut window, "Detail cannot be restored in this file.");
    // Подставной помощник итогов пробы не пишет, и формат снова под подозрением.
    ends(&mut window, Ok(()));
    calm(&mut window);
    // Плавность не ждёт вечно.
    smooth::ordered(&mut window);
}
