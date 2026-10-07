//! S17: документный переход -> paused plan -> texture -> нарисованный preview.
use super::{
    EditorApp,
    preview_transport_tests::video_project,
    tests::{raw_input, run_frame, run_frame_output},
};
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::{
        clip_style::CropInsets,
        ids::ClipId,
        keyframe::KeyframeParameter,
        project::{ClipEdge, Speed, TrackState},
        time::Time,
    },
    playback::{clock::ClockState, simulated::Scenario},
    state::player::{PreviewStatus, TransportAction},
};
use egui::{Context, FullOutput};

pub(super) fn at(seconds: f64) -> Time {
    Time::try_from_secs_f64(seconds).unwrap()
}
pub(super) fn settle(context: &Context, app: &mut EditorApp, time: f64) -> FullOutput {
    for _ in 0..3 {
        run_frame(context, app, Vec::new(), time);
    }
    run_frame_output(context, app, raw_input(Vec::new(), time))
}
pub(super) fn playing() -> (EditorApp, Context, ClipId) {
    let mut app =
        EditorApp::for_tests_with_project(AppConfig::default(), video_project(Time::ZERO));
    let clip = app.document().tracks()[0].clips()[0].id();
    let context = Context::default();
    settle(&context, &mut app, 0.0);
    app.apply_transport_action(TransportAction::Seek(at(1.0)));
    settle(&context, &mut app, 0.0);
    app.apply_transport_action(TransportAction::TogglePlayback);
    settle(&context, &mut app, 0.2);
    assert!(app.state.player.is_playing());
    (app, context, clip)
}
pub(super) fn command(app: &mut EditorApp, command: EditorCommand) {
    app.apply_actions(vec![EditorAction::Command(command)]);
}
fn assert_drawn(context: &Context, app: &EditorApp, output: FullOutput) {
    let texture = app
        .frames
        .current()
        .expect("new frame reached surface")
        .texture()
        .id();
    assert!(context.tessellate(output.shapes, output.pixels_per_point).iter().any(|primitive| matches!(&primitive.primitive, egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == texture)));
}

#[test]
fn split_trim_speed_crop_and_keyframe_pause_and_draw_new_generation_at_current_position() {
    for edit in 0..5 {
        let (mut app, context, clip) = playing();
        let position = app.state.player.playhead();
        let old_stamp = app.frames.current().unwrap().document();
        let old_texture = app.frames.current().unwrap().texture().id();
        let mut style = app.document().clip(clip).unwrap().style().clone();
        style.crop = CropInsets::new(0.1, 0.0, 0.0, 0.0);
        let change = match edit {
            0 => EditorCommand::SplitClip { clip, at: at(2.0) },
            1 => EditorCommand::TrimClip {
                clip,
                edge: ClipEdge::End,
                at: at(4.0),
            },
            2 => EditorCommand::SetClipSpeed {
                clip,
                speed: Speed::from_multiplier(2.0).unwrap(),
            },
            3 => EditorCommand::SetClipStyle { clip, style },
            _ => EditorCommand::SetClipKeyframe {
                clip,
                parameter: KeyframeParameter::PositionX,
                at: Time::ZERO,
                value: 120.0,
            },
        };
        command(&mut app, change);
        assert_eq!(
            app.state.player.playback_state(),
            ClockState::Paused,
            "edit {edit} must pause immediately"
        );
        assert_eq!(app.state.player.playhead(), position);
        let output = settle(&context, &mut app, 0.3);
        assert_eq!(app.state.player.preview_status(), PreviewStatus::Ready);
        assert_ne!(app.frames.current().unwrap().document(), old_stamp);
        assert_ne!(app.frames.current().unwrap().texture().id(), old_texture);
        assert_eq!(app.state.player.playhead(), position);
        assert_drawn(&context, &app, output);
        settle(&context, &mut app, 100.0);
        assert_eq!(app.state.player.playhead(), position);
    }
}

#[test]
fn marker_lock_selection_save_and_noop_keep_playing_without_reinstall_or_commands() {
    let (mut app, context, clip) = playing();
    let stamp = app.frames.current().unwrap().document();
    let track = app.document().tracks()[0].id();
    let commands = app.playback.simulation().commands();
    let style = app.document().clip(clip).unwrap().style().clone();
    command(&mut app, EditorCommand::SetClipStyle { clip, style });
    command(&mut app, EditorCommand::AddMarker { at: at(3.0) });
    command(
        &mut app,
        EditorCommand::SetTrackState {
            track,
            state: TrackState::Lock(true),
        },
    );
    app.state.select_clip(clip);
    // Savepoint не меняет документный смысл и не должен перепривязать frame.
    let save = app.controller.begin_save().unwrap();
    assert!(
        app.controller
            .complete_save(save.ticket, std::time::SystemTime::now())
    );
    let output = settle(&context, &mut app, 0.4);
    assert!(app.state.player.is_playing());
    assert_eq!(app.frames.current().unwrap().document(), stamp);
    assert_eq!(app.playback.simulation().commands(), commands);
    assert!(app.state.player.playhead() > at(1.2));
    assert_drawn(&context, &app, output);
    app.apply_actions(vec![EditorAction::Undo]);
    settle(&context, &mut app, 0.5);
    assert!(
        app.state.player.is_playing(),
        "undo lock also preserves playback"
    );
    assert_eq!(app.frames.current().unwrap().document(), stamp);
}

#[test]
fn gesture_apply_cancel_and_commit_preserve_history_and_refresh_before_commit() {
    let (mut app, context, clip) = playing();
    let original = app.document().clone();
    let old_stamp = app.frames.current().unwrap().document();
    let mut style = app.document().clip(clip).unwrap().style().clone();
    style.pos_x = 80.0;
    // Реальный pointer-held frame: compose иначе правильно завершает жест
    // при отсутствии нажатой кнопки, как при потерянном mouse release.
    run_frame(
        &context,
        &mut app,
        super::tests::pointer_events(egui::pos2(-100.0, -100.0), true),
        0.2,
    );
    app.apply_actions(vec![EditorAction::BeginGesture]);
    command(
        &mut app,
        EditorCommand::SetClipStyle {
            clip,
            style: style.clone(),
        },
    );
    let output = settle(&context, &mut app, 0.3);
    assert!(!app.state.player.is_playing());
    assert_ne!(app.frames.current().unwrap().document(), old_stamp);
    assert!(app.controller.gesture_active());
    assert_drawn(&context, &app, output);
    let changed = app.frames.current().unwrap().document();
    app.apply_actions(vec![EditorAction::CancelGesture]);
    let output = settle(&context, &mut app, 0.4);
    assert_eq!(app.document(), &original);
    assert_ne!(app.frames.current().unwrap().document(), changed);
    assert_drawn(&context, &app, output);
    app.apply_actions(vec![EditorAction::BeginGesture]);
    command(
        &mut app,
        EditorCommand::SetClipStyle {
            clip,
            style: style.clone(),
        },
    );
    style.pos_x = 160.0;
    command(&mut app, EditorCommand::SetClipStyle { clip, style });
    settle(&context, &mut app, 0.5);
    let stamp = app.frames.current().unwrap().document();
    let uploads = app.frames.uploaded_frames();
    app.apply_actions(vec![EditorAction::CommitGesture]);
    settle(&context, &mut app, 0.6);
    assert_eq!(app.frames.current().unwrap().document(), stamp);
    assert_eq!(
        app.frames.uploaded_frames(),
        uploads,
        "commit must not rebuild already applied plan"
    );
    app.apply_actions(vec![EditorAction::Undo]);
    assert_eq!(app.document(), &original, "one undo reverts whole gesture");
    let output = settle(&context, &mut app, 0.7);
    assert_ne!(app.frames.current().unwrap().document(), stamp);
    assert_drawn(&context, &app, output);
    app.apply_actions(vec![EditorAction::Redo]);
    let output = settle(&context, &mut app, 0.8);
    assert_eq!(app.document().clip(clip).unwrap().style().pos_x, 160.0);
    assert_eq!(app.state.player.playback_state(), ClockState::Paused);
    assert_drawn(&context, &app, output);
}

#[test]
fn shrink_clamps_position_and_delete_last_clip_stops_output_and_clears_surface() {
    let (mut app, context, clip) = playing();
    app.apply_transport_action(TransportAction::Seek(at(4.0)));
    settle(&context, &mut app, 0.3);
    app.apply_transport_action(TransportAction::TogglePlayback);
    command(
        &mut app,
        EditorCommand::TrimClip {
            clip,
            edge: ClipEdge::End,
            at: at(2.0),
        },
    );
    settle(&context, &mut app, 0.4);
    assert_eq!(app.state.player.playhead(), at(2.0));
    assert!(!app.state.player.is_playing());
    app.apply_transport_action(TransportAction::Seek(at(0.5)));
    settle(&context, &mut app, 0.4);
    app.apply_transport_action(TransportAction::TogglePlayback);
    assert!(app.state.player.is_playing());
    command(&mut app, EditorCommand::DeleteClip { clip });
    assert!(
        !app.state.player.is_playing(),
        "delete during Play pauses immediately"
    );
    settle(&context, &mut app, 0.5);
    assert_eq!(app.state.player.playhead(), Time::ZERO);
    assert!(!app.state.player.is_playing());
    assert_eq!(app.playback.retiring_count(), 0);
    assert!(app.frames.current().is_none());
    assert_eq!(app.state.player.preview_status(), PreviewStatus::NoFrame);
}

#[test]
fn changed_plan_unsupported_failure_is_visible_and_does_not_resume_old_output() {
    for scenario in [Scenario::Unsupported, Scenario::Failed] {
        let (mut app, context, clip) = playing();
        app.playback.simulation().set_scenario(scenario);
        command(&mut app, EditorCommand::SplitClip { clip, at: at(2.0) });
        settle(&context, &mut app, 0.3);
        let labels = run_frame(&context, &mut app, Vec::new(), 0.3);
        let expected = if scenario == Scenario::Unsupported {
            PreviewStatus::Unsupported
        } else {
            PreviewStatus::Failed
        };
        assert_eq!(app.state.player.preview_status(), expected);
        assert!(!app.state.player.is_playing());
        assert!(labels.iter().any(
            |label| label.contains(if scenario == Scenario::Unsupported {
                "Preview unsupported"
            } else {
                "Preview failed"
            })
        ));
        assert!(
            app.state
                .last_notice
                .as_ref()
                .is_some_and(|notice| notice.contains("Playback"))
        );
    }
}

#[test]
fn late_old_frame_is_returned_once_without_upload_then_empty_drains_every_lease() {
    let (mut app, context, clip) = playing();
    let control = app.playback.simulation().clone();
    let uploads = app.frames.uploaded_frames();
    let returned = control.return_count();
    control.queue_late_frame_on_release();
    command(&mut app, EditorCommand::SplitClip { clip, at: at(2.0) });
    assert_eq!(
        control.late_frame_count(),
        1,
        "old owner produced a queued real payload during release"
    );
    assert_eq!(
        app.frames.uploaded_frames(),
        uploads,
        "retirement must not upload old payloads"
    );
    let output = settle(&context, &mut app, 0.3);
    assert_drawn(&context, &app, output);
    assert_eq!(app.playback.retiring_count(), 0);
    assert_eq!(
        control.return_count(),
        returned + 2,
        "retained and late old frame returned once each"
    );
    app.replace_document(
        crate::model::project::Project::new(app.document().settings()),
        crate::editor::DocumentOrigin::New,
    );
    settle(&context, &mut app, 0.4);
    assert_eq!(
        control.return_count(),
        control.frames(),
        "all issued payloads returned to original owners"
    );
    let returned = control.return_count();
    settle(&context, &mut app, 100.0);
    assert_eq!(control.return_count(), returned, "cleanup is idempotent");
    assert!(app.frames.current().is_none());
    assert_eq!(app.playback.retiring_count(), 0);
}

#[test]
fn unused_library_change_preserves_play_but_used_relink_draws_new_paused_frame() {
    use crate::model::media::{MediaSourceSpec, MediaStreams};
    let (mut app, context, clip) = playing();
    let stamp = app.frames.current().unwrap().document();
    let commands = app.playback.simulation().commands();
    command(
        &mut app,
        EditorCommand::AddMediaSource {
            spec: MediaSourceSpec::new(
                "unused",
                MediaStreams {
                    video: true,
                    audio: false,
                },
                at(8.0),
            ),
        },
    );
    settle(&context, &mut app, 0.3);
    assert!(app.state.player.is_playing());
    assert_eq!(app.frames.current().unwrap().document(), stamp);
    assert_eq!(app.playback.simulation().commands(), commands);
    let media = match app.document().clip(clip).unwrap().content() {
        crate::model::project::ClipContent::Media(media) => *media,
        _ => panic!("media fixture"),
    };
    command(
        &mut app,
        EditorCommand::RelinkMediaSource {
            media,
            path: "/review/relinked.mp4".into(),
        },
    );
    assert!(!app.state.player.is_playing());
    let output = settle(&context, &mut app, 0.4);
    assert_ne!(app.frames.current().unwrap().document(), stamp);
    assert_drawn(&context, &app, output);
    app.apply_actions(vec![EditorAction::Undo]);
    let output = settle(&context, &mut app, 0.5);
    assert_eq!(
        app.document().media_source(media).unwrap().asset_path(),
        None
    );
    assert_drawn(&context, &app, output);
}

#[test]
fn visibility_and_audio_mute_pause_but_lock_uses_same_command_without_pause() {
    let (mut app, context, _) = playing();
    let video = app.document().tracks()[0].id();
    command(
        &mut app,
        EditorCommand::SetTrackState {
            track: video,
            state: TrackState::Visibility(false),
        },
    );
    settle(&context, &mut app, 0.3);
    assert!(!app.state.player.is_playing());
    assert_eq!(app.state.player.preview_status(), PreviewStatus::NoFrame);
    app.apply_actions(vec![EditorAction::Undo]);
    let output = settle(&context, &mut app, 0.4);
    assert_drawn(&context, &app, output);
    let mut app = EditorApp::for_tests(AppConfig::default());
    let context = Context::default();
    settle(&context, &mut app, 0.0);
    app.apply_transport_action(TransportAction::TogglePlayback);
    settle(&context, &mut app, 0.2);
    let audio = app
        .document()
        .tracks()
        .iter()
        .find(|track| track.kind() == crate::model::project::TrackKind::Audio)
        .unwrap()
        .id();
    let stamp = app.frames.current().unwrap().document();
    command(
        &mut app,
        EditorCommand::SetTrackState {
            track: audio,
            state: TrackState::Muted(true),
        },
    );
    assert!(!app.state.player.is_playing());
    let output = settle(&context, &mut app, 0.3);
    assert_eq!(app.state.player.preview_status(), PreviewStatus::Ready);
    assert_ne!(app.frames.current().unwrap().document(), stamp);
    assert_drawn(&context, &app, output);
}

#[test]
fn rebuild_error_is_cached_until_document_changes_and_undo_restores_drawn_frame() {
    use crate::model::settings::{AudioSettings, ProjectSettings};
    let (mut app, context, _) = playing();
    let position = app.state.player.playhead();
    let original = app.document().clone();
    let settings = app.document().settings();
    let unsupported = ProjectSettings::new(
        settings.frame_size(),
        settings.frame_rate(),
        AudioSettings::new(48_000, 6).unwrap(),
    );
    command(
        &mut app,
        EditorCommand::SetProjectSettings {
            settings: unsupported,
        },
    );
    let labels = run_frame(&context, &mut app, Vec::new(), 0.3);
    assert_eq!(app.state.player.preview_status(), PreviewStatus::Failed);
    assert!(!app.state.player.is_playing());
    assert_eq!(app.state.player.playhead(), position);
    assert!(labels.iter().any(|label| label == "Preview failed"));
    assert!(
        app.state
            .last_notice
            .as_ref()
            .is_some_and(|notice| notice.contains("Unsupported audio channel layout"))
    );
    app.state.last_notice = None;
    settle(&context, &mut app, 0.4);
    assert_eq!(
        app.state.last_notice, None,
        "failed rebuild must not repeat each redraw"
    );
    app.apply_actions(vec![EditorAction::Undo]);
    let output = settle(&context, &mut app, 0.5);
    assert_eq!(app.document(), &original);
    assert_eq!(app.state.player.preview_status(), PreviewStatus::Ready);
    assert_eq!(app.state.player.playhead(), position);
    assert_drawn(&context, &app, output);
}

#[test]
fn semantic_boundary_handles_absent_sources_and_is_readonly_for_active_runtime() {
    use crate::playback::plan::PlaybackPlan;
    let empty =
        crate::model::project::Project::new(crate::model::settings::ProjectSettings::default());
    let empty_plan = PlaybackPlan::snapshot(&empty).unwrap();
    assert!(empty_plan.has_same_playback_as(&empty_plan.clone()));
    let (app, _, clip) = playing();
    let document = app.document().clone();
    let revision = app.controller.revision();
    let commands = app.playback.simulation().commands();
    let returns = app.playback.simulation().return_count();
    let position = app.state.player.playhead();
    let plan = PlaybackPlan::snapshot(app.document()).unwrap();
    assert!(plan.has_same_playback_as(&plan.clone()));
    assert!(!plan.has_same_playback_as(&empty_plan));
    assert!(!empty_plan.has_same_playback_as(&plan));
    let mut edited = document.clone();
    let mut style = edited.clip(clip).unwrap().style().clone();
    style.scale_y = 2.0;
    edited.set_clip_style(clip, style).unwrap();
    let changed = PlaybackPlan::snapshot(&edited).unwrap();
    assert!(!plan.has_same_playback_as(&changed));
    assert!(!changed.has_same_playback_as(&plan));
    assert_eq!(app.document(), &document);
    assert_eq!(app.controller.revision(), revision);
    assert_eq!(app.state.player.playhead(), position);
    assert!(app.state.player.is_playing());
    assert_eq!(app.playback.simulation().commands(), commands);
    assert_eq!(app.playback.simulation().return_count(), returns);
}

#[test]
fn open_empty_after_play_ack_stops_and_drains_even_a_late_old_frame() {
    let (mut app, context, _) = playing();
    let control = app.playback.simulation().clone();
    control.queue_late_frame_on_release();
    app.replace_document(
        crate::model::project::Project::new(app.document().settings()),
        crate::editor::DocumentOrigin::File {
            written_at: Some(std::time::SystemTime::UNIX_EPOCH),
        },
    );
    settle(&context, &mut app, 0.3);
    assert_eq!(control.late_frame_count(), 1);
    assert_eq!(control.return_count(), control.frames());
    assert_eq!(app.state.player.playhead(), Time::ZERO);
    assert!(!app.state.player.is_playing());
    assert!(!app.playback.has_pending());
    assert!(!app.playback.has_work());
    assert_eq!(app.playback.retiring_count(), 0);
    assert!(app.frames.current().is_none());
    assert_eq!(app.state.player.preview_status(), PreviewStatus::NoFrame);
}
