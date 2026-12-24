//! Стабилизация в настоящем окне: включить, покрутить, подержать предмет, увидеть ответ.
use super::super::{
    editing_tests::{Window, seconds},
    tracking_desk::tests::{FRAMES, answer, draw_box, objects, opened, sightings},
};
use crate::model::{
    ids::ClipId,
    steadiness::{Steadiness, SteadyMode},
};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    error::EngineError,
    steady::{Hold, Steadied, SteadyBy, SteadyNeed, SteadyProgress},
    tracking::TrackingProgress,
};
use std::sync::Arc;

fn steadiness(window: &Window, clip: ClipId) -> Option<Steadiness> {
    let document = window.harness.state().document();
    document.clip(clip).unwrap().steadiness().copied()
}

fn wanted(window: &mut Window) -> Vec<SteadyNeed> {
    window.app().fake_steady.state().wanted.clone()
}

fn ready(zoom: f64, hold_zoom: Option<f64>) -> SteadyProgress {
    SteadyProgress::Ready(Arc::new(Steadied::shifted([0.05, 0.0], zoom, hold_zoom)))
}

fn reply(window: &mut Window, progress: SteadyProgress) {
    window.app().fake_steady.answer(progress);
    window.settle();
}

#[test]
fn a_clip_is_steadied_from_the_inspector_and_the_player_gets_the_answer() {
    let (mut window, clip) = opened();
    assert!(wanted(&mut window).is_empty());
    window.click("Smooth");
    let wish = steadiness(&window, clip).expect("включено");
    assert_eq!(wish.mode(), SteadyMode::Smooth);
    let needs = wanted(&mut window);
    assert_eq!(needs.len(), 1);
    let SteadyBy::Camera(filmed) = &needs[0].by else {
        panic!("{needs:?}");
    };
    assert!(filmed.source.ends_with("street.mp4"));
    assert_eq!(needs[0].wish.hold, Hold::Smooth { window: 0.5 });
    assert!((needs[0].wish.most_zoom - 1.15).abs() < 1e-6);
    window.harness.get_by_label("Studying the camera… 0%");

    let steady = |window: &mut Window| {
        let state = window.app().fake_playback().state();
        state.timeline.visual_tracks[0].clips[0].steady.clone()
    };
    assert!(steady(&mut window).is_none(), "пока виден снятый кадр");
    reply(&mut window, ready(1.08, None));
    assert!(steady(&mut window).is_some(), "ответ дошёл до плеера сам");
    window
        .harness
        .get_by_label("Zoomed in 8% to hide the edges");

    // Часть клипа тёмная: об этом говорится прямо, а остальное выправлено.
    let dark = Steadied::shifted([0.05, 0.0], 1.08, None).with_unseen(0.222);
    reply(&mut window, SteadyProgress::Ready(Arc::new(dark)));
    let warning = "Nothing to hold on to in 22% of the clip, so the camera is guessed there.";
    window.harness.get_by_label(warning);
    window
        .harness
        .get_by_label("Zoomed in 8% to hide the edges");
    reply(&mut window, ready(1.08, None));
    assert!(window.harness.query_by_label(warning).is_none());

    window.click("Tripod");
    assert_eq!(
        steadiness(&window, clip).unwrap().mode(),
        SteadyMode::Tripod
    );
    assert_eq!(wanted(&mut window)[0].wish.hold, Hold::Tripod);
    // Не хватило приближения: сколько нужно, известно, и поставить его можно одной кнопкой.
    reply(&mut window, ready(1.15, Some(1.431)));
    window
        .harness
        .get_by_label("The camera moves too far to stand still, so it glides.");
    window.click("Zoom in 44% to hold");
    assert_eq!(steadiness(&window, clip).unwrap().most_zoom(), 44.0);
    window.press(Modifiers::CTRL, Key::Z);
    reply(&mut window, ready(1.15, Some(2.0)));
    window.harness.get_by_label(
        "The camera moves too far to stand still, so it glides. Trim the clip or choose Smooth.",
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(
        steadiness(&window, clip).unwrap().mode(),
        SteadyMode::Smooth
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert!(steadiness(&window, clip).is_none());
    assert!(steady(&mut window).is_none(), "отмена вернула снятый кадр");
    assert!(wanted(&mut window).is_empty());

    window.click("Smooth");
    let failure = SteadyProgress::Failed(EngineError::NothingToTrack);
    reply(&mut window, failure);
    window
        .harness
        .get_by_label("There is nothing to hold on to in this clip.");
    window.click("Off");
    assert!(steadiness(&window, clip).is_none());
}

#[test]
fn an_object_is_drawn_and_held_in_one_go() {
    let (mut window, clip) = opened();
    window.click("Object");
    assert!(steadiness(&window, clip).is_none(), "держать ещё нечего");
    draw_box(&mut window);
    window.settle();
    let found = TrackingProgress {
        sightings: sightings(FRAMES),
        share: 1.0,
        outcome: Some(Ok(())),
    };
    answer(&mut window, found);
    let object = objects(&window)[0].0;
    let wish = steadiness(&window, clip).expect("кадр держит предмет");
    assert_eq!(wish.mode(), SteadyMode::Object(object));
    let needs = wanted(&mut window);
    let SteadyBy::Object { frames, .. } = &needs[0].by else {
        panic!("{needs:?}");
    };
    assert_eq!(frames.len(), FRAMES as usize);
    assert!((frames[90].place[0] - 0.03).abs() < 1e-5);

    // Рамка предмета на экране едет вместе с выправленным кадром.
    let middle = |window: &Window| {
        let document = window.harness.state().document();
        let known = document.tracked_objects().get(object).unwrap();
        let shown = document
            .object_on_clip(clip, known.path(), known.outline())
            .unwrap();
        shown.pose_at(seconds(1.0)).place.x
    };
    let before = middle(&window);
    reply(&mut window, ready(1.0, None));
    let width = {
        let document = window.harness.state().document();
        document.settings().frame_size().width() as f32
    };
    let moved = middle(&window) - before;
    assert!((moved - 0.05 * width).abs() < 0.5, "{moved}");
    // Одна отмена убирает и предмет, и стабилизацию.
    window.press(Modifiers::CTRL, Key::Z);
    assert!(steadiness(&window, clip).is_none() && objects(&window).is_empty());
}
