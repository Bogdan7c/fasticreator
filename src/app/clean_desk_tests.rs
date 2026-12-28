//! Чистка шума в настоящем окне: включить, дождаться, поменять силу и передумать.
use super::super::{editing_tests::Window, smooth_desk::tests as smooth};
use crate::{
    cache_making::{CacheEvent, CacheTask, Stop},
    model::ids::ClipId,
    test_support::TempDir,
};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use media_engine::denoise::{CleanPart, NoiseLook};

fn opened(folder: &TempDir, speed: f32) -> (Window, ClipId) {
    let (mut window, clip) = smooth::opened(folder, speed);
    let home = folder.path().join("clean");
    window.app().playback.keep_clean_footage_in(home);
    window.settle();
    // Файл сначала взвешивают ради лёгких копий: проверка чистки начинается, когда это позади.
    smooth::wait(&mut window);
    finish(&mut window, Ok(()));
    (window, clip)
}

fn toggle(window: &mut Window) {
    let find = |window: &Window| {
        let switch = window
            .harness
            .get_by_role_and_label(Role::CheckBox, "Remove noise");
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

/// Последний кусок, который попросили вычистить.
fn ordered(window: &mut Window) -> Option<CleanPart> {
    let maker = window.app().fake_cache_maker.state();
    maker.started.iter().rev().find_map(|task| match task {
        CacheTask::Clean { part, .. } => Some(part.clone()),
        _ => None,
    })
}

fn finish(window: &mut Window, outcome: Result<(), Stop>) {
    window.app().fake_cache_maker.state().events = vec![CacheEvent::Ended(outcome)];
    window.settle();
}

fn strength(window: &Window, clip: ClipId) -> u8 {
    let document = window.harness.state().document();
    document.clip(clip).unwrap().style().denoise
}

#[test]
fn noise_is_removed_when_edits_calm_down_and_smooth_frames_wait_for_it() {
    let folder = TempDir::new("clean-desk");
    let (mut window, clip) = opened(&folder, 0.5);
    toggle(&mut window);
    assert_eq!(strength(&window, clip), 100);
    window.harness.get_by_label("Removing noise… 0%");
    window.click("Smooth");
    smooth::wait(&mut window);
    let part = ordered(&mut window).expect("чистить пора");
    assert_eq!((part.number, part.look), (0, NoiseLook::default()));
    assert!(smooth::ordered(&mut window).is_none(), "рисуют по чистому");

    window.app().fake_cache_maker.state().events = vec![CacheEvent::Progress(0.5)];
    window.settle();
    window.harness.get_by_label("Removing noise… 50%");
    let shelf = window.app().playback.shelves().clean.clone();
    shelf.keep_unmade(&part).unwrap();
    finish(&mut window, Ok(()));
    assert!(window.harness.query_by_label_contains("Removing").is_none());
    smooth::wait(&mut window);
    let drawn = smooth::ordered(&mut window).expect("теперь можно рисовать");
    assert_eq!(drawn.retouch.clean.unwrap().percent, 100);

    // Отмена возвращает и плавность, и шум; чистить снова не надо.
    let count = window.app().fake_cache_maker.state().started.len();
    toggle(&mut window);
    assert_eq!(strength(&window, clip), 0);
    toggle(&mut window);
    smooth::wait(&mut window);
    let maker = window.app().fake_cache_maker.state();
    let again = maker.started[count..].iter();
    let again = again.filter(|task| matches!(task, CacheTask::Clean { .. }));
    assert_eq!(again.count(), 0, "готовое второй раз не чистят");
}

#[test]
fn a_file_that_cannot_be_cleaned_says_so_and_does_not_stop_the_rest() {
    let folder = TempDir::new("clean-failed");
    let (mut window, _) = opened(&folder, 0.5);
    toggle(&mut window);
    window.click("Smooth");
    smooth::wait(&mut window);
    assert!(ordered(&mut window).is_some());
    finish(&mut window, Err(Stop::from("Transparent".to_owned())));
    window
        .harness
        .get_by_label("Noise cannot be removed from this file.");
    // После неудачи формат записи проверяют заново.
    finish(&mut window, Ok(()));
    smooth::wait(&mut window);
    assert!(
        smooth::ordered(&mut window).is_some(),
        "плавность не ждёт вечно"
    );
}

/// Настройка меняет и то, с какой силой чистка включается, и то, как она идёт.
#[test]
fn settings_decide_the_starting_strength_and_the_number_of_frames() {
    let folder = TempDir::new("clean-settings");
    let (mut window, clip) = opened(&folder, 1.0);
    let settings = crate::workspace::NoiseSettings {
        frames: 2,
        strength: 70,
    };
    window.app().change_settings(|own| own.noise = settings);
    window.settle();
    toggle(&mut window);
    assert_eq!(strength(&window, clip), 70);
    smooth::wait(&mut window);
    assert_eq!(ordered(&mut window).unwrap().look.neighbours, 2);
}
