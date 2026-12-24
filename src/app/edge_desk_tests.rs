//! Края впрок в настоящем окне: начать, уступить видеокарту, показать итог.
use super::super::{editing_tests::Window, tracking_desk::tests::opened};
use crate::{
    cache_making::{CacheEvent, CacheTask, Stop, fake::FakeState},
    model::steadiness::EdgeCover,
    state::player::TransportAction,
    test_support::TempDir,
};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    films::FilmQuality,
    steady::{EdgePart, Steadied, SteadyProgress},
};
use std::sync::{Arc, MutexGuard};

fn maker(window: &mut Window) -> MutexGuard<'_, FakeState> {
    window.app().fake_cache_maker.state()
}

/// Окно, где стабилизация уже ответила, но краёв ещё нет. Отдаёт просьбу о них.
fn lacking() -> (Window, crate::model::ids::ClipId, EdgePart) {
    let (mut window, clip) = opened();
    window.click("Smooth");
    let fill = window.app().fake_steady.state().wanted[0].fill.clone();
    let part = EdgePart::covering(&fill.expect("края просят сами")).remove(0);
    window.app().fake_steady.state().lacking = vec![part.clone()];
    let path = Arc::new(Steadied::shifted([0.0; 2], 1.2, None));
    window.app().fake_steady.answer(SteadyProgress::Ready(path));
    window.settle();
    (window, clip, part)
}

/// Проходит время, за которое правки успевают стихнуть.
fn wait(window: &mut Window) {
    let background = &window.app().config.background;
    let pause = background.cache_start_delay.as_secs_f64();
    let now = |window: &Window| window.harness.ctx.input(|input| input.time);
    let start = now(window);
    while now(window) <= start + pause {
        window.harness.step();
    }
    window.settle();
}

#[test]
fn edges_are_made_when_edits_calm_down_and_the_clip_says_so() {
    let (mut window, _, part) = lacking();
    assert!(
        maker(&mut window).started.is_empty(),
        "правка только что была"
    );
    window
        .harness
        .get_by_label("Zoomed in 20% to hide the edges");
    window.harness.get_by_label("Filling the edges… 0%");
    wait(&mut window);
    let task = CacheTask::edges(&part, FilmQuality::default());
    assert_eq!(maker(&mut window).started, [task]);
    maker(&mut window).events = vec![CacheEvent::Progress(0.43)];
    window.settle();
    window.harness.get_by_label("Filling the edges… 43%");
    maker(&mut window).events = vec![CacheEvent::Ended(Ok(()))];
    window.settle();
    assert!(
        window.app().fake_steady.state().lacking.is_empty(),
        "движок знает о куске"
    );
    assert!(window.harness.query_by_label_contains("Filling").is_none());
    wait(&mut window);
    assert_eq!(maker(&mut window).started.len(), 1);
}

#[test]
fn playback_makes_the_work_wait() {
    let (mut window, ..) = lacking();
    wait(&mut window);
    assert!(!maker(&mut window).is_held);
    let play = TransportAction::TogglePlayback;
    window.app().apply_transport_action(play);
    window.settle();
    assert!(maker(&mut window).is_held);
}

#[test]
fn an_export_takes_the_card_for_itself() {
    let (mut window, ..) = lacking();
    wait(&mut window);
    let folder = TempDir::new("edges-export");
    let output = folder.path().join("film.mp4");
    window.click("Export");
    window.app().export_ui.set_output(&output);
    window.app().export_ui.accept();
    window.click("Export video");
    window.settle();
    assert_eq!(maker(&mut window).dropped, 1);
    wait(&mut window);
    assert_eq!(
        maker(&mut window).started.len(),
        1,
        "пока идёт экспорт, края ждут"
    );
}

#[test]
fn a_part_that_failed_is_not_tried_again_and_an_unwanted_one_is_dropped() {
    let (mut window, ..) = lacking();
    wait(&mut window);
    let reason = "No space".to_owned();
    maker(&mut window).events = vec![CacheEvent::Ended(Err(Stop::Failed(reason)))];
    window.settle();
    window
        .harness
        .get_by_label("The edges cannot be filled, so the picture is zoomed in.");
    wait(&mut window);
    assert_eq!(maker(&mut window).started.len(), 1);

    let (mut window, clip, _) = lacking();
    wait(&mut window);
    let switch = window
        .harness
        .get_by_role_and_label(Role::CheckBox, "Fill edges");
    switch.click();
    window.settle();
    let document = window.harness.state().document();
    let wish = document.clip(clip).unwrap().steadiness().unwrap();
    assert_eq!(wish.edges(), EdgeCover::Zoom);
    assert!(window.app().fake_steady.state().wanted[0].fill.is_none());
    window.app().fake_steady.state().lacking.clear();
    window.settle();
    assert_eq!(maker(&mut window).dropped, 1);
}
