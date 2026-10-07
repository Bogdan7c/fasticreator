//! S16: настоящий UI frame -> intent -> observed clock -> continuous texture.
//! Texture upload/egui mesh доказывают synthetic presentation, не GPU submit.
use super::{
    EditorApp,
    tests::{pointer_events, raw_input, run_frame, run_frame_output},
};
use crate::{
    config::AppConfig,
    editor::DocumentOrigin,
    model::{
        fixtures::{Fixture, FixtureId},
        time::Time,
    },
    playback::{clock::ClockState, simulated::Scenario},
    state::player::{PreviewStatus, TransportAction},
};
use eframe::egui::{Context, Event, Key, Modifiers, Pos2};
fn at(seconds: f64) -> Time {
    Time::try_from_secs_f64(seconds).unwrap()
}
fn settle(context: &Context, app: &mut EditorApp, time: f64) {
    for _ in 0..3 {
        run_frame(context, app, Vec::new(), time);
    }
}
fn play_position(output: &eframe::egui::FullOutput) -> Pos2 {
    let expected =
        fasticut_ui::glyphs::window_chrome::PLAY.mask_size_points(output.pixels_per_point);
    output
        .shapes
        .iter()
        .find_map(|clipped| {
            let eframe::egui::Shape::Mesh(mesh) = &clipped.shape else {
                return None;
            };
            if mesh.texture_id == eframe::egui::TextureId::default() {
                return None;
            }
            let points: Vec<_> = mesh.vertices.iter().map(|v| v.pos).collect();
            let rect = eframe::egui::Rect::from_points(&points);
            ((rect.size() - expected).abs().max_elem() < 0.1
                && clipped.clip_rect.contains_rect(rect))
            .then(|| rect.center())
        })
        .expect("actual Play glyph")
}
#[test]
fn actual_play_button_streams_multiple_frames_pause_and_observation_never_seek() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let original = app.document().clone();
    let context = Context::default();
    settle(&context, &mut app, 0.0);
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let play = play_position(&output);
    run_frame(&context, &mut app, pointer_events(play, true), 0.01);
    let released = run_frame_output(
        &context,
        &mut app,
        raw_input(pointer_events(play, false), 0.02),
    );
    assert!(
        released
            .viewport_output
            .values()
            .any(|viewport| { viewport.repaint_delay <= app.config.playback.progress_interval })
    );
    assert!(app.state.player.is_playing);
    run_frame(&context, &mut app, Vec::new(), 0.1);
    let commands = app.playback.simulation().commands();
    let first = app.frames.current().unwrap().at();
    let uploads = app.frames.uploaded_frames();
    let mut output = context.run_ui(raw_input(Vec::new(), 0.3), |ui| app.compose(ui));
    assert!(app.frames.current().unwrap().at() > first);
    assert!(app.frames.uploaded_frames() > uploads);
    let texture = app.frames.current().unwrap().texture().id();
    assert!(output.textures_delta.set.contains_key(&texture));
    assert!(context.tessellate(output.shapes.clone(), output.pixels_per_point).iter().any(|primitive| matches!(&primitive.primitive, eframe::egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == texture)));
    output.textures_delta.clear();
    assert_eq!(
        app.playback.simulation().commands(),
        commands,
        "clock projection must not send seek or transport again"
    );
    assert_eq!(
        app.frames.current().unwrap().origin(),
        crate::media::FrameOrigin::Simulated
    );
    // Keyboard использует тот же transport route и останавливает common clock.
    run_frame(
        &context,
        &mut app,
        vec![Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        }],
        0.4,
    );
    assert_eq!(app.state.player.playback_state, ClockState::Paused);
    let paused = app.state.player.playhead;
    let uploads = app.frames.uploaded_frames();
    run_frame(&context, &mut app, Vec::new(), 50.0);
    assert_eq!(app.state.player.playhead, paused);
    assert_eq!(app.frames.uploaded_frames(), uploads);
    assert_eq!(app.document(), &original);
}
#[test]
fn pending_failure_offline_and_unsupported_are_drawn_without_finite_provider() {
    for (scenario, expected, label) in [
        (
            Scenario::Pending,
            PreviewStatus::Loading,
            "Loading preview…",
        ),
        (Scenario::Failed, PreviewStatus::Failed, "Preview failed"),
        (Scenario::Offline, PreviewStatus::Offline, "Preview offline"),
        (
            Scenario::Unsupported,
            PreviewStatus::Unsupported,
            "Preview unsupported",
        ),
    ] {
        let mut app = EditorApp::for_tests(AppConfig::default());
        app.playback.simulation().set_scenario(scenario);
        let context = Context::default();
        settle(&context, &mut app, 0.0);
        let labels = run_frame(&context, &mut app, Vec::new(), 0.5);
        assert_eq!(app.state.player.preview_status, expected);
        assert!(labels.iter().any(|text| text == label), "{labels:?}");
        assert!(app.frames.current().is_none());
        if scenario == Scenario::Pending {
            app.apply_transport_action(TransportAction::BeginScrub {
                at: at(1.0),
                pause_playback: true,
            });
            let labels = run_frame(&context, &mut app, Vec::new(), 0.6);
            assert_eq!(app.state.player.preview_status, PreviewStatus::Seeking);
            assert!(labels.iter().any(|text| text == "Seeking…"));
        }
    }
}
#[test]
fn fractional_seek_separates_requested_and_shown_and_frame_step_uses_project_fps() {
    let mut app = EditorApp::for_tests_with_fixture(
        AppConfig::default(),
        Fixture::load(FixtureId::FractionalFrameRate),
    );
    let context = Context::default();
    settle(&context, &mut app, 0.0);
    let target = at(1.017);
    app.apply_transport_action(TransportAction::Seek(target));
    settle(&context, &mut app, 0.1);
    let shown = app.frames.current().unwrap().at();
    assert_eq!(app.state.player.playhead, target);
    assert_ne!(shown, target);
    assert!(shown <= target);
    let step = app.document().settings().frame_rate().frame_duration();
    assert!(target.checked_sub(shown).unwrap() < step);
    app.apply_transport_action(TransportAction::StepFrames(1));
    settle(&context, &mut app, 0.2);
    assert_eq!(app.state.player.playhead, target.checked_add(step).unwrap());
    assert_eq!(app.state.player.playback_state, ClockState::Paused);
}
#[test]
fn monitor_off_keeps_time_buffering_freezes_without_jump_and_preserves_texture() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let context = Context::default();
    settle(&context, &mut app, 0.0);
    app.apply_transport_action(TransportAction::ToggleAudioMonitoring);
    app.apply_transport_action(TransportAction::TogglePlayback);
    settle(&context, &mut app, 0.4);
    assert!(!app.state.player.monitor_audio);
    assert_eq!(app.state.player.playhead, at(0.4));
    let shown = app.frames.current().unwrap().at();
    app.playback.set_buffering(true);
    let labels = run_frame(&context, &mut app, Vec::new(), 0.5);
    assert!(labels.iter().any(|text| text == "Buffering…"));
    assert_eq!(app.state.player.playback_state, ClockState::Buffering);
    run_frame(&context, &mut app, Vec::new(), 100.0);
    assert_eq!(app.state.player.playhead, at(0.4));
    assert_eq!(app.frames.current().unwrap().at(), shown);
    app.playback.set_buffering(false);
    // Recovery устанавливает baseline на последнем frozen poll, а не в начале underrun.
    run_frame(&context, &mut app, Vec::new(), 100.0);
    run_frame(&context, &mut app, Vec::new(), 100.2);
    assert_eq!(app.state.player.playhead, at(0.6));
}
#[test]
fn gap_retains_texture_and_new_empty_drains_old_playing_runtime() {
    let mut app = EditorApp::for_tests_with_fixture(
        AppConfig::default(),
        Fixture::load(FixtureId::ClipsWithGaps),
    );
    let context = Context::default();
    settle(&context, &mut app, 0.0);
    let shown = app.frames.current().unwrap().at();
    app.apply_transport_action(TransportAction::Seek(at(4.0)));
    settle(&context, &mut app, 0.1);
    assert_eq!(app.state.player.preview_status, PreviewStatus::NoFrame);
    assert_eq!(app.frames.current().unwrap().at(), shown);
    app.apply_transport_action(TransportAction::GoToStart);
    settle(&context, &mut app, 0.2);
    app.apply_transport_action(TransportAction::TogglePlayback);
    settle(&context, &mut app, 0.4);
    let frames = app.playback.simulation().frames();
    app.replace_document(
        Fixture::load(FixtureId::EmptyProject).into_project(),
        DocumentOrigin::New,
    );
    settle(&context, &mut app, 10.0);
    assert!(app.frames.current().is_none());
    assert_eq!(app.state.player.playhead, Time::ZERO);
    assert!(!app.state.player.is_playing);
    assert_eq!(app.playback.retiring_count(), 0);
    assert_eq!(app.playback.simulation().frames(), frames);
}
#[test]
fn invalid_capacity_is_an_explicit_failure_not_an_alternative_ui_clock() {
    let mut config = AppConfig::default();
    config.playback.source_limit = std::num::NonZeroUsize::new(1).unwrap();
    let mut app = EditorApp::for_tests(config);
    let context = Context::default();
    run_frame(&context, &mut app, Vec::new(), 0.0);
    assert_eq!(app.state.player.preview_status, PreviewStatus::Failed);
    assert!(
        app.state
            .last_notice
            .as_ref()
            .is_some_and(|s| s.contains("InvalidCapacity"))
    );
    assert!(app.frames.current().is_none());
    app.state.last_notice = None;
    app.apply_transport_action(TransportAction::SetPreviewZoom(150));
    run_frame(&context, &mut app, Vec::new(), 0.5);
    assert_eq!(app.state.player.preview_zoom, 150.0);
    assert_eq!(
        app.state.last_notice, None,
        "failed initialization must not retry each UI frame"
    );
}

#[test]
fn actual_timecode_input_seeks_fractional_stream_and_monitor_survives_rebuild() {
    let mut app = EditorApp::for_tests_with_fixture(
        AppConfig::default(),
        Fixture::load(FixtureId::FractionalFrameRate),
    );
    let context = Context::default();
    settle(&context, &mut app, 0.0);
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let position = super::tests::text_centers(&output.shapes, "00:00:00:00")
        .into_iter()
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .expect("painted timecode");
    run_frame(&context, &mut app, pointer_events(position, true), 0.01);
    run_frame(&context, &mut app, pointer_events(position, false), 0.02);
    let id = context.memory(|m| m.focused()).expect("clicked TextEdit");
    let mut edit = eframe::egui::TextEdit::load_state(&context, id).unwrap();
    edit.cursor
        .set_char_range(Some(eframe::egui::text::CCursorRange::two(
            eframe::egui::text::CCursor::new(0),
            eframe::egui::text::CCursor::new(11),
        )));
    eframe::egui::TextEdit::store_state(&context, id, edit);
    run_frame(
        &context,
        &mut app,
        vec![
            Event::Text("00:00:01:15".into()),
            Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        ],
        0.03,
    );
    settle(&context, &mut app, 0.04);
    let target =
        crate::state::parse_timecode("00:00:01:15", app.document().settings().frame_rate())
            .unwrap();
    assert_eq!(app.state.player.playhead, target);
    assert_eq!(app.frames.current().unwrap().at(), target);
    app.apply_transport_action(TransportAction::ToggleAudioMonitoring);
    assert_eq!(
        app.playback.output_monitor(),
        crate::playback::audio::Monitor::Off
    );
    app.apply_preview_actions(vec![crate::ui::preview::PreviewAction::SetPreviewQuality(
        crate::model::settings::PreviewQuality::Draft,
    )]);
    settle(&context, &mut app, 0.05);
    assert!(!app.state.player.monitor_audio);
    assert_eq!(
        app.playback.output_monitor(),
        crate::playback::audio::Monitor::Off
    );
    assert_eq!(app.frames.current().unwrap().texture().size(), [960, 540]);
}

#[test]
fn continuous_playback_crosses_split_and_auto_follows_observed_position() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let clip = app.document().tracks()[2].clips()[0].id();
    app.apply_actions(vec![crate::editor::EditorAction::Command(
        crate::editor::EditorCommand::SplitClip { clip, at: at(2.0) },
    )]);
    let context = Context::default();
    settle(&context, &mut app, 0.0);
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let play = play_position(&output);
    run_frame(&context, &mut app, pointer_events(play, true), 0.01);
    run_frame(&context, &mut app, pointer_events(play, false), 0.02);
    run_frame(&context, &mut app, Vec::new(), 1.0);
    let before = app.frames.current().unwrap().at();
    run_frame(&context, &mut app, Vec::new(), 2.6);
    assert!(app.state.player.playhead > at(2.0));
    assert!(app.frames.current().unwrap().at() > at(2.0));
    assert!(app.frames.current().unwrap().at() > before);
    assert!(app.state.player.is_playing);
    let span = crate::model::time::TimeSpan::of_project(app.document().content_duration());
    let width = 900.0;
    app.state.timeline.zoom_to(200.0, 0.0, span, width);
    let before = app.state.timeline.view(span, width).visible_start();
    run_frame(&context, &mut app, Vec::new(), 30.0);
    let view = app.state.timeline.view(span, width);
    assert!(view.visible_start() > before);
    assert!(app.state.player.playhead >= view.visible_start());
    assert!(app.state.player.playhead <= view.visible_range(width).end());
}

pub(super) fn video_project(trim: Time) -> crate::model::project::Project {
    use crate::model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind},
        settings::{FrameRate, ProjectSettings},
        time::TimeRange,
    };
    let settings = ProjectSettings::new(
        ProjectSettings::default().frame_size(),
        FrameRate::new(30_000, 1001).unwrap(),
        ProjectSettings::default().audio(),
    );
    let mut project = Project::new(settings);
    let media = project
        .add_source(MediaSourceSpec::new(
            "source",
            MediaStreams {
                video: true,
                audio: false,
            },
            at(10.0),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Video, "video");
    project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "trimmed",
                media,
                MediaKind::Video,
                TimeRange::new(Time::ZERO, at(5.0)).unwrap(),
                trim,
                Speed::NORMAL,
            ),
        )
        .unwrap();
    project
}
#[test]
fn fractional_trim_preroll_still_uploads_the_active_composition() {
    let trim = Time::from_ticks(
        crate::model::settings::FrameRate::new(30_000, 1001)
            .unwrap()
            .frame_duration()
            .ticks()
            / 2,
    );
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), video_project(trim));
    let context = Context::default();
    run_frame(&context, &mut app, Vec::new(), 0.0);
    let mut output = context.run_ui(raw_input(Vec::new(), 0.1), |ui| app.compose(ui));
    let shown = app.frames.current().unwrap();
    assert!(
        shown.at() < Time::ZERO,
        "actual PTS projects before trimmed clip entry"
    );
    assert_eq!(app.state.player.playhead, Time::ZERO);
    assert_eq!(app.state.player.preview_status, PreviewStatus::Ready);
    let deltas = &output.textures_delta.set[&shown.texture().id()];
    let eframe::egui::ImageData::Color(image) = &deltas.last().unwrap().image;
    let empty_marker =
        crate::media::mock::composition_marker(Some(&crate::media::PreviewComposition::empty()));
    assert_ne!(
        image.pixels[0].b(),
        empty_marker,
        "trimmed source must contribute pixels, not a blank composition"
    );
    assert!(context.tessellate(output.shapes.clone(), output.pixels_per_point).iter().any(|p| matches!(&p.primitive, eframe::egui::epaint::Primitive::Mesh(m) if m.texture_id == shown.texture().id())));
    output.textures_delta.clear();
}
#[test]
fn bounded_command_queue_retries_latest_seek_and_renders_it_without_more_input() {
    let mut config = AppConfig::default();
    config.playback.command_capacity = std::num::NonZeroUsize::new(1).unwrap();
    let mut app = EditorApp::for_tests_with_project(config, video_project(Time::ZERO));
    let context = Context::default();
    settle(&context, &mut app, 0.0);
    let commands = app.playback.simulation().commands();
    for index in 0..100 {
        app.apply_transport_action(TransportAction::Seek(at(1.0 + f64::from(index) / 1000.0)));
    }
    let target = at(1.099);
    assert_eq!(app.state.player.playhead, target);
    for _ in 0..8 {
        run_frame(&context, &mut app, Vec::new(), 0.1);
    }
    assert_eq!(app.state.player.preview_status, PreviewStatus::Ready);
    let shown = app.frames.current().unwrap().at();
    assert!(shown <= target);
    assert!(
        target.checked_sub(shown).unwrap()
            < app.document().settings().frame_rate().frame_duration()
    );
    assert!(
        app.playback.simulation().commands() - commands < 10,
        "Full preserves latest intent rather than enqueueing the flood"
    );
}
