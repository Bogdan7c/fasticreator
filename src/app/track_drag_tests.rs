//! Приёмка продолжения жеста после переноса клипа между дорожками.

use super::gesture_tests::{project_with_clip, secs, video_chips, without_step_eleven_modes};
use super::tests::{pointer_events, run_frame};
use super::*;
use crate::model::project::TrackKind;
use crate::test_support::DirectEdits;
use egui::{Context, Event, Pos2};

// ID клипа остаётся прежним после переезда: последующие кадры движения и отпускание
// обслуживают тот же жест, а Undo возвращает и дорожку, и время одной записью.
#[test]
fn dragging_between_tracks_keeps_following_the_pointer_and_one_undo() {
    let (mut project, original_track, clip) = project_with_clip((0.0, 4.0), 0.0, 4.0, 1.0);
    let destination = project.add_track(TrackKind::Video, "Destination");
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    without_step_eleven_modes(&mut app);
    let context = Context::default();
    let chip = video_chips(&context, &mut app)[0];
    let press = chip.center();
    let crossed = Pos2::new(press.x + 30.0, press.y + app.config.layout.track_height);

    run_frame(&context, &mut app, pointer_events(press, true), 1.0);
    for step in 1..=2 {
        run_frame(
            &context,
            &mut app,
            vec![Event::PointerMoved(crossed)],
            1.0 + step as f64 * 0.01,
        );
    }
    assert!(
        app.document()
            .track(destination)
            .unwrap()
            .clip(clip)
            .is_some()
    );
    let first_start = app.document().clip(clip).unwrap().start();
    assert!(app.controller.gesture_active());

    // Следующее движение происходит уже после применения смены дорожки.
    let release = Pos2::new(crossed.x + 80.0, crossed.y);
    run_frame(&context, &mut app, vec![Event::PointerMoved(release)], 1.03);
    run_frame(&context, &mut app, pointer_events(release, false), 1.04);
    assert!(app.document().clip(clip).unwrap().start() > first_start);
    assert!(!app.controller.gesture_active());
    assert!(app.state.timeline.drag().is_none());
    assert!(app.controller.can_undo());

    app.controller
        .undo()
        .expect("жест отменяется одной записью");
    assert!(
        app.document()
            .track(original_track)
            .unwrap()
            .clip(clip)
            .is_some()
    );
    assert_eq!(app.document().clip(clip).unwrap().start(), secs(0.0));
    assert!(!app.controller.can_undo());
}
