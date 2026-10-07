//! Событие OS close → настоящий UI вопрос → file worker → playback drain → Close.
use super::*;
use crate::app::close::CloseState;
use crate::state::player::TransportAction;
use std::sync::mpsc::{self, Receiver, Sender};

pub(super) fn wait_for_close(
    context: &Context,
    app: &mut EditorApp,
    start: f64,
) -> egui::FullOutput {
    for step in 0..100 {
        let output = run_frame_output(
            context,
            app,
            raw_input(Vec::new(), start + step as f64 * 0.01),
        );
        if viewport_commands(&output).contains(&ViewportCommand::Close) {
            assert_eq!(app.close, CloseState::Complete);
            assert_eq!(app.playback.retiring_count(), 0);
            assert!(app.frames.current().is_none());
            return output;
        }
        assert!(
            output.viewport_output[&ViewportId::ROOT].repaint_delay
                <= app.config.background.poll_interval
        );
    }
    panic!("confirmed close did not physically drain playback");
}

fn frame(context: &Context, app: &mut EditorApp, time: f64) -> egui::FullOutput {
    run_frame_output(context, app, raw_input(Vec::new(), time))
}

fn answer_button(
    context: &Context,
    app: &mut EditorApp,
    label: &str,
    time: f64,
) -> egui::FullOutput {
    frame(context, app, time);
    let output = frame(context, app, time + 0.01);
    let point = text_center(&output.shapes, label).expect("unsaved choice is drawn");
    run_frame_output(
        context,
        app,
        raw_input(
            super::super::tests::pointer_events(point, true),
            time + 0.02,
        ),
    );
    run_frame_output(
        context,
        app,
        raw_input(
            super::super::tests::pointer_events(point, false),
            time + 0.03,
        ),
    )
}

fn start_playing(context: &Context, app: &mut EditorApp) {
    for _ in 0..4 {
        frame(context, app, 0.0);
    }
    app.apply_transport_action(TransportAction::TogglePlayback);
    let output = frame(context, app, 0.1);
    assert!(app.state.player.is_playing());
    let texture = app
        .frames
        .current()
        .expect("playback frame is retained")
        .texture()
        .id();
    assert!(context.tessellate(output.shapes, output.pixels_per_point).iter().any(|primitive|
        matches!(&primitive.primitive, egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == texture)));
}

#[test]
fn cancel_close_and_cancel_save_picker_keep_document_and_playback_alive() {
    for choice in ["Cancel", "Save"] {
        let mut app = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
        let context = Context::default();
        start_playing(&context, &mut app);
        edit_document(&mut app, 1.0);
        let document = app.document().clone();
        let control = app.playback.simulation().clone();
        let output = run_frame_output(&context, &mut app, close_request_input(0.2));
        assert!(viewport_commands(&output).contains(&ViewportCommand::CancelClose));
        let output = answer_button(&context, &mut app, choice, 0.3);
        assert!(!viewport_commands(&output).contains(&ViewportCommand::Close));
        assert_eq!(app.close, CloseState::Open);
        assert_eq!(app.document(), &document);
        assert_eq!(app.playback.retiring_count(), 0);
        let frames = control.frames();
        frame(&context, &mut app, 0.8);
        assert!(app.state.player.is_playing());
        assert!(
            control.frames() > frames,
            "rejected close did not stop the stream"
        );
        assert_eq!(
            app.save.question(),
            if choice == "Save" {
                Some(PendingIntent::CloseWindow)
            } else {
                None
            }
        );
    }
}

#[test]
fn failed_close_save_returns_the_question_and_retry_writes_before_shutdown() {
    let directory = TempDir::new("s20-close-failure");
    let path = directory.path().join("close.fcut");
    let mut app = app_with_files(
        None,
        Some(path.clone()),
        Box::new(FlakyWriter::failing_once()),
    );
    let context = Context::default();
    start_playing(&context, &mut app);
    edit_document(&mut app, 1.0);
    run_frame_output(&context, &mut app, close_request_input(0.2));
    let mut output = answer_button(&context, &mut app, "Save", 0.3);
    for step in 0..SAVE_WAIT_STEPS {
        assert!(!viewport_commands(&output).contains(&ViewportCommand::Close));
        if app.controller.save_state() == SaveState::SaveFailed {
            break;
        }
        assert!(
            output.viewport_output[&ViewportId::ROOT].repaint_delay
                <= app.config.background.poll_interval
        );
        std::thread::sleep(Duration::from_millis(1));
        output = frame(&context, &mut app, 0.4 + step as f64 * 0.001);
    }
    assert_eq!(app.controller.save_state(), SaveState::SaveFailed);
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    assert_eq!(app.close, CloseState::Open);
    assert!(app.state.player.is_playing());
    assert!(!path.exists());
    app.apply_unsaved_answer(UnsavedAnswer::Save);
    // Отсутствие внешнего input: только запрошенные кадры прогоняют настоящий file worker.
    for step in 0..SAVE_WAIT_STEPS {
        output = frame(&context, &mut app, 3.0 + step as f64 * 0.001);
        if viewport_commands(&output).contains(&ViewportCommand::Close) {
            break;
        }
        assert!(
            output.viewport_output[&ViewportId::ROOT].repaint_delay
                <= app.config.background.poll_interval
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(viewport_commands(&output).contains(&ViewportCommand::Close));
    assert_eq!(load_document(&path).unwrap().document, *app.document());
    assert_eq!(app.playback.retiring_count(), 0);
    assert!(app.frames.current().is_none());
}

struct GatedWriter {
    started: Sender<()>,
    proceed: Receiver<()>,
}
impl ProjectWriter for GatedWriter {
    fn write(
        &self,
        path: &std::path::Path,
        bytes: &[u8],
    ) -> Result<SystemTime, crate::project_file::WriteError> {
        self.started.send(()).unwrap();
        // Panic/disconnected test не зависает в SaveWorker::Drop.
        self.proceed
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| crate::project_file::WriteError::Write {
                path: path.to_owned(),
                kind: std::io::ErrorKind::TimedOut,
            })?;
        AtomicProjectWriter::new().write(path, bytes)
    }
}

#[test]
fn close_save_waits_for_the_latest_document_not_the_first_written_snapshot() {
    let directory = TempDir::new("s20-close-latest");
    let path = directory.path().join("latest.fcut");
    let (started, writes) = mpsc::channel();
    let (proceed, permission) = mpsc::channel();
    let mut app = app_with_files(
        None,
        Some(path.clone()),
        Box::new(GatedWriter {
            started,
            proceed: permission,
        }),
    );
    let context = Context::default();
    start_playing(&context, &mut app);
    edit_document(&mut app, 1.0);
    run_frame_output(&context, &mut app, close_request_input(0.2));
    answer_button(&context, &mut app, "Save", 0.3);
    writes.recv_timeout(Duration::from_secs(2)).unwrap();
    let repeated = run_frame_output(&context, &mut app, close_request_input(0.35));
    assert!(viewport_commands(&repeated).contains(&ViewportCommand::CancelClose));
    assert_eq!(
        app.save.question(),
        None,
        "a second close must not create a misleading cancellable question while already saving for close"
    );
    // Правка уже после снимка записи: close обязан ждать повторной записи.
    edit_document(&mut app, 2.0);
    proceed.send(()).unwrap();
    for step in 0..SAVE_WAIT_STEPS {
        let output = frame(&context, &mut app, 0.4 + step as f64 * 0.001);
        assert!(!viewport_commands(&output).contains(&ViewportCommand::Close));
        if writes.try_recv().is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(load_document(&path).unwrap().document.markers().len(), 1);
    assert_eq!(app.controller.save_state(), SaveState::Saving);
    assert_eq!(app.close, CloseState::Open);
    proceed.send(()).unwrap();
    wait_for_save(&mut app);
    let document = app.document().clone();
    app.state.select_clip(document.tracks()[2].clips()[0].id());
    app.state
        .activate_input_zone(crate::state::EditorInputZone::Timeline);
    let mut output = run_frame_output(
        &context,
        &mut app,
        raw_input(super::super::tests::key_press(egui::Key::Delete), 3.0),
    );
    if !viewport_commands(&output).contains(&ViewportCommand::Close) {
        output = wait_for_close(&context, &mut app, 3.1);
    }
    assert!(viewport_commands(&output).contains(&ViewportCommand::Close));
    assert_eq!(
        app.document(),
        &document,
        "approval was consumed before new document input"
    );
    assert_eq!(load_document(&path).unwrap().document, *app.document());
    assert_eq!(app.document().markers().len(), 2);
}

#[test]
fn discard_drains_late_frames_once_and_close_is_not_reissued() {
    let mut app = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
    let context = Context::default();
    start_playing(&context, &mut app);
    edit_document(&mut app, 1.0);
    let control = app.playback.simulation().clone();
    control.queue_late_frame_on_release();
    run_frame_output(&context, &mut app, close_request_input(0.2));
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    wait_for_close(&context, &mut app, 0.3);
    assert!(control.late_frame_count() > 0);
    assert_eq!(control.return_count(), control.frames());
    let returns = control.return_count();
    let commands = control.commands();
    let document = app.document().clone();
    let output = frame(&context, &mut app, 2.0);
    assert!(!viewport_commands(&output).contains(&ViewportCommand::Close));
    assert_eq!(control.return_count(), returns);
    assert_eq!(control.commands(), commands);
    assert_eq!(app.document(), &document);
}

#[test]
fn empty_project_close_has_no_playback_resource_to_wait_for() {
    let mut app = EditorApp::for_tests_with_project(
        AppConfig::default(),
        crate::model::project::Project::new(Default::default()),
    );
    let context = Context::default();
    let output = run_frame_output(&context, &mut app, close_request_input(0.0));
    assert!(viewport_commands(&output).contains(&ViewportCommand::Close));
    assert_eq!(app.close, CloseState::Complete);
}

#[test]
fn failed_playback_still_returns_owners_before_confirmed_close() {
    let mut app = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
    let context = Context::default();
    start_playing(&context, &mut app);
    let control = app.playback.simulation().clone();
    control.set_scenario(crate::playback::simulated::Scenario::Failed);
    frame(&context, &mut app, 0.2);
    let output = run_frame_output(&context, &mut app, close_request_input(0.3));
    if !viewport_commands(&output).contains(&ViewportCommand::Close) {
        wait_for_close(&context, &mut app, 0.4);
    }
    assert_eq!(app.close, CloseState::Complete);
    assert_eq!(control.return_count(), control.frames());
    assert_eq!(app.playback.retiring_count(), 0);
}
