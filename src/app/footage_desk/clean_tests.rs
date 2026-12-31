//! Чистка шума в настоящем окне: включить, дождаться, поменять силу и передумать.
use super::{
    super::{
        cache_stand::{calm, does, ends, until, working},
        editing_tests::Window,
    },
    smooth_tests::{self as smooth, says},
};
use crate::{
    cache_making::{CacheTask, Stop},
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
    calm(&mut window);
    ends(&mut window, Ok(()));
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

/// Ждёт, пока помощник возьмётся чистить.
fn ordered(window: &mut Window) -> CleanPart {
    working(window, "чистки", |task| match task {
        CacheTask::Clean { part, .. } => Some(part.clone()),
        _ => None,
    })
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
    says(&mut window, "Removing noise… 0%");
    window.click("Smooth");
    calm(&mut window);
    let part = ordered(&mut window);
    assert_eq!((part.number, part.look), (0, NoiseLook::default()));
    assert!(!smooth::is_ordered(&mut window), "рисуют по чистому");

    does(&mut window, 0.5);
    says(&mut window, "Removing noise… 50%");
    let shelf = window.app().playback.shelves().clean.clone();
    shelf.keep_unmade(&part).unwrap();
    ends(&mut window, Ok(()));
    until(&mut window, "чистого", |window| {
        window.harness.query_by_label_contains("Removing").is_none()
    });
    calm(&mut window);
    let drawn = smooth::ordered(&mut window);
    assert_eq!(drawn.retouch.clean.unwrap().percent, 100);

    // Отмена возвращает и плавность, и шум; чистить снова не надо.
    let count = window.app().fake_cache_maker.state().started.len();
    toggle(&mut window);
    assert_eq!(strength(&window, clip), 0);
    toggle(&mut window);
    calm(&mut window);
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
    calm(&mut window);
    ordered(&mut window);
    ends(&mut window, Err(Stop::from("Transparent".to_owned())));
    says(&mut window, "Noise cannot be removed from this file.");
    // После неудачи формат записи проверяют заново.
    ends(&mut window, Ok(()));
    calm(&mut window);
    // Плавность не ждёт вечно.
    smooth::ordered(&mut window);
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
    calm(&mut window);
    assert_eq!(ordered(&mut window).look.neighbours, 2);
}
