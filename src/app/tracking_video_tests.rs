#![allow(clippy::unwrap_used)]
//! Видео поставили из другого файла, пока в нём искали предмет.
use crate::{
    app::{
        editing_tests::Window,
        tracking_desk::tests::{
            FRAMES, draw_box, finish, objects, opened, ordered, sightings, wait_for_rest,
        },
    },
    editor::EditorCommand,
    engine::object_tracking::fake::TrackingProgress,
    state::track_tool::SearchStage,
    test_support::TempDir,
};
use egui_kittest::kittest::Queryable as _;
use std::path::{Path, PathBuf};

/// Файл переехал: ролик тот же, и поиск идёт дальше сам. На его месте оказался другой: рамку обводили не на нём, поэтому окно говорит об этом и ждёт, а ищет по кнопке.
#[test]
fn a_search_goes_on_in_a_moved_video_and_asks_about_another_one() {
    let folder = TempDir::new("tracked-video");
    let put = |name: &str, film: u8| {
        let file = folder.file(name);
        std::fs::write(&file, vec![film; 300_000]).unwrap();
        file
    };
    let (mut window, clip) = opened();
    let media = window.app().document().clip(clip).unwrap().media_source();
    let media = media.unwrap();
    let relink = |window: &mut Window, file: &Path| {
        let path = file.to_str().unwrap().to_owned();
        let relinked = EditorCommand::RelinkMediaSource { media, path };
        window.app().apply_command(relinked);
        window.settle();
    };
    let looks_in = |window: &mut Window, file: PathBuf| {
        window.wait_until("поиск в этом файле", |window| {
            let state = window.app().fake_tracker.state();
            let mut orders = state.orders.values();
            state.orders.len() == 1 && orders.all(|order| order.file == file)
        });
    };
    let stage = |window: &mut Window| {
        let searches = &window.app().state.track_tool.searches;
        searches.first().map(|search| search.stage)
    };
    let first = put("street.mp4", 1);
    relink(&mut window, &first);
    window.click("Track an object");
    draw_box(&mut window);
    assert_eq!(ordered(&mut window).file, first);

    let moved = put("moved.mp4", 1);
    relink(&mut window, &moved);
    looks_in(&mut window, moved);
    assert!(matches!(stage(&mut window), Some(SearchStage::Looking(_))));
    let notice = window.app().state.last_notice.clone();
    assert!(!notice.is_some_and(|notice| notice.contains("another video")));

    let another = put("another.mp4", 2);
    relink(&mut window, &another);
    window.wait_until("вопроса", |window| {
        stage(window) == Some(SearchStage::OtherVideo)
    });
    wait_for_rest(&mut window);
    let notice = window.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("another video"), "{notice}");
    window.settle();
    assert_eq!(
        stage(&mut window),
        Some(SearchStage::OtherVideo),
        "вопрос ждёт"
    );

    window.click("Track here");
    looks_in(&mut window, another);
    finish(&mut window);
    assert_eq!(objects(&window).len(), 1);
}

/// Окно свернули, и кадров у него нет, а файл переехал. Искать продолжают в нём же, и предмет ложится в проект.
#[test]
fn a_minimized_window_goes_on_looking_in_a_moved_video() {
    let folder = TempDir::new("tracked-minimized");
    let put = |name: &str| {
        let file = folder.file(name);
        std::fs::write(&file, vec![1; 300_000]).unwrap();
        file
    };
    let (mut window, clip) = opened();
    let media = window.app().document().clip(clip).unwrap().media_source();
    let media = media.unwrap();
    let relink = |window: &mut Window, file: &Path| {
        let path = file.to_str().unwrap().to_owned();
        let relinked = EditorCommand::RelinkMediaSource { media, path };
        window.app().controller.apply(relinked).unwrap();
    };
    let first = put("street.mp4");
    relink(&mut window, &first);
    window.settle();
    window.click("Track an object");
    draw_box(&mut window);
    assert_eq!(ordered(&mut window).file, first);

    let moved = put("moved.mp4");
    relink(&mut window, &moved);
    window.wait_while_minimized("поиска в новом файле", |app| {
        let state = app.fake_tracker.state();
        let mut orders = state.orders.values();
        state.orders.len() == 1 && orders.all(|order| order.file == moved)
    });
    answers_in_full(&mut window);
    window.wait_while_minimized("предмета", |app| {
        let document = app.controller.stored_document();
        document.tracked_objects().iter().next().is_some()
    });
    wait_for_rest(&mut window);
    assert!(window.app().state.track_tool.searches.is_empty());
}

/// Трекер ответил на всё, а окна для этого не нужно.
fn answers_in_full(window: &mut Window) {
    let mut state = window.app().fake_tracker.state();
    let number = *state.orders.keys().next().unwrap();
    let found = TrackingProgress {
        sightings: sightings(FRAMES),
        share: 1.0,
        outcome: Some(Ok(())),
    };
    state.progress.insert(number, found);
}

/// Передумали искать на новом видео или убрали его: вопрос уходит вместе с причиной.
#[test]
fn the_question_about_another_video_can_be_closed() {
    let folder = TempDir::new("tracked-video-closed");
    let put = |name: &str, film: u8| {
        let file = folder.file(name);
        std::fs::write(&file, vec![film; 300_000]).unwrap();
        file.to_str().unwrap().to_owned()
    };
    let (mut window, clip) = opened();
    let media = window.app().document().clip(clip).unwrap().media_source();
    let media = media.unwrap();
    let relink = |window: &mut Window, path| {
        let relinked = EditorCommand::RelinkMediaSource { media, path };
        window.app().apply_command(relinked);
        window.settle();
    };
    relink(&mut window, put("street.mp4", 1));
    window.click("Track an object");
    draw_box(&mut window);
    ordered(&mut window);
    relink(&mut window, put("another.mp4", 2));
    window.wait_until("вопроса", |window| {
        window.harness.query_by_label("Track here").is_some()
    });
    window.click("Stop tracking");
    assert!(window.app().state.track_tool.searches.is_empty());
    window.settle();
    assert!(window.app().state.track_tool.searches.is_empty());
    assert!(objects(&window).is_empty());
}
