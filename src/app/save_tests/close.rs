//! Событие OS close → настоящий UI вопрос → file worker → playback drain → Close.
use super::*;
use crate::app::close::CloseState;
use crate::saving::Autosaving;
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

pub(super) fn answer_button(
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
        .id;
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
        let output = run_frame_output(&context, &mut app, close_request_input(0.2));
        assert!(viewport_commands(&output).contains(&ViewportCommand::CancelClose));
        let output = answer_button(&context, &mut app, choice, 0.3);
        assert!(!viewport_commands(&output).contains(&ViewportCommand::Close));
        assert_eq!(app.close, CloseState::Open);
        assert_eq!(app.document(), &document);
        let position = app.state.player.playhead();
        frame(&context, &mut app, 0.8);
        assert!(app.state.player.is_playing());
        assert!(
            app.state.player.playhead() > position,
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
    let path = directory.path().join("close.fcreator");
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
    assert!(app.frames.current().is_none());
}

pub(super) struct GatedWriter {
    pub(super) started: Sender<()>,
    pub(super) proceed: Receiver<()>,
}
impl ProjectWriter for GatedWriter {
    fn write(
        &self,
        path: &std::path::Path,
        bytes: &[u8],
        over: Over,
    ) -> Result<SystemTime, crate::project_file::WriteError> {
        // Кому-то важно лишь, что запись стоит, а не когда она началась.
        let _ = self.started.send(());
        // Panic/disconnected test не зависает, когда писарь уходит.
        self.proceed
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| crate::project_file::WriteError::Write {
                path: path.to_owned(),
                kind: std::io::ErrorKind::TimedOut,
            })?;
        AtomicProjectWriter::new().write(path, bytes, over)
    }
}

#[test]
fn close_save_waits_for_the_latest_document_not_the_first_written_snapshot() {
    let directory = TempDir::new("s20-close-latest");
    let path = directory.path().join("latest.fcreator");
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

/// Приложение с проектом, у которого уже есть файл и правка поверх него.
pub(super) fn saved_and_edited(
    path: &std::path::Path,
    writer: Box<dyn ProjectWriter>,
) -> EditorApp {
    let mut app = app_with_files(None, Some(path.to_owned()), writer);
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    edit_document(&mut app, 2.0);
    app
}

/// Проект сохраняет себя сам, и окно не спрашивает о том, что и так запишет.
#[test]
fn close_with_autosave_writes_the_work_and_does_not_ask() {
    let directory = TempDir::new("close-autosave");
    let path = directory.file("project.fcreator");
    let mut app = saved_and_edited(&path, Box::new(AtomicProjectWriter::new()));
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    assert_eq!(app.controller.save_state(), SaveState::Dirty);
    let context = Context::default();
    run_frame_output(&context, &mut app, close_request_input(0.1));
    assert_eq!(app.save.question(), None);
    wait_for_close(&context, &mut app, 0.2);
    let written = load_document(&path).unwrap().document;
    assert_eq!(written.markers().len(), 2);
}

/// Записать не удалось — тогда вопрос нужен: без ответа работа пропала бы.
#[test]
fn close_with_autosave_asks_when_the_write_fails() {
    let directory = TempDir::new("close-autosave-failed");
    let path = directory.file("project.fcreator");
    let writer = FakeWriter::failing(std::io::ErrorKind::PermissionDenied);
    // Первая запись не удалась, но файл человек уже выбрал.
    let mut app = saved_and_edited(&path, Box::new(writer));
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    let context = Context::default();
    run_frame_output(&context, &mut app, close_request_input(0.1));
    wait_for_save(&mut app);
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    assert_eq!(app.close, CloseState::Open);
}

/// Человек сам нажал Save и сразу закрыл окно: запись уже идёт, и спрашивать о ней нечего. Но правка, сделанная после, — уже
/// повод спросить: автосохранение выключено.
#[test]
fn close_right_after_saving_asks_only_about_what_came_later() {
    for later in [None, Some(3.0)] {
        let directory = TempDir::new("close-after-save");
        let path = directory.file("project.fcreator");
        let (started, writes) = mpsc::channel();
        let (proceed, permission) = mpsc::channel();
        let writer = GatedWriter {
            started,
            proceed: permission,
        };
        proceed.send(()).unwrap();
        let mut app = saved_and_edited(&path, Box::new(writer));
        app.apply_file_choice(FileMenuChoice::Save);
        assert_eq!(app.controller.save_state(), SaveState::Saving);
        if let Some(at) = later {
            edit_document(&mut app, at);
        }
        app.request_close();
        assert_eq!(app.save.question(), None, "запись ещё идёт");
        drop(writes);
        proceed.send(()).unwrap();
        wait_for_save(&mut app);
        if later.is_some() {
            assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
            assert_eq!(app.close, CloseState::Open);
        } else {
            wait_for_close(&Context::default(), &mut app, 0.2);
        }
    }
}

/// Вопрос уже на экране, а проект тем временем записали. Спрашивать больше не о чем: окно закрывается, как и просили.
#[test]
fn a_question_that_lost_its_reason_answers_itself() {
    let directory = TempDir::new("close-question");
    let path = directory.file("project.fcreator");
    let mut app = saved_and_edited(&path, Box::new(AtomicProjectWriter::new()));
    app.request_close();
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_close(&Context::default(), &mut app, 0.2);
    assert_eq!(load_document(&path).unwrap().document.markers().len(), 2);
}

#[test]
fn discard_stops_playback_and_close_is_not_reissued() {
    let mut app = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
    let context = Context::default();
    start_playing(&context, &mut app);
    edit_document(&mut app, 1.0);
    let playback = app.fake_playback().clone();
    run_frame_output(&context, &mut app, close_request_input(0.2));
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    wait_for_close(&context, &mut app, 0.3);
    // Проигрыватель уничтожен вместе с потоками: вторая ссылка только у этой проверки и приложения.
    let seeks = playback.state().seeks;
    app.apply_transport_action(TransportAction::GoToStart);
    assert_eq!(playback.state().seeks, seeks);
    let document = app.document().clone();
    let output = frame(&context, &mut app, 2.0);
    assert!(!viewport_commands(&output).contains(&ViewportCommand::Close));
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

fn quit_key(time: f64) -> egui::RawInput {
    let press = |pressed| egui::Event::Key {
        key: egui::Key::Q,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
    };
    raw_input(vec![press(true), press(false)], time)
}

/// egui сам понимает Ctrl+Q как немедленное закрытие. Правки при этом пропадали без вопроса.
#[test]
fn quit_key_asks_about_unsaved_changes_like_the_close_button() {
    let mut app = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
    let context = Context::default();
    frame(&context, &mut app, 0.0);
    edit_document(&mut app, 1.0);
    let output = run_frame_output(&context, &mut app, quit_key(0.1));
    assert!(!viewport_commands(&output).contains(&ViewportCommand::Close));
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    // Повторное нажатие поверх вопроса не становится ответом «не сохранять».
    let output = run_frame_output(&context, &mut app, quit_key(0.2));
    assert!(!viewport_commands(&output).contains(&ViewportCommand::Close));
    assert!(!app.close_is_confirmed());
}

#[test]
fn quit_key_closes_an_untouched_project_at_once() {
    let mut app = EditorApp::for_tests_with_project(
        AppConfig::default(),
        crate::model::project::Project::new(Default::default()),
    );
    let context = Context::default();
    frame(&context, &mut app, 0.0);
    let output = run_frame_output(&context, &mut app, quit_key(0.1));
    assert!(viewport_commands(&output).contains(&ViewportCommand::Close));
    assert!(app.close_is_confirmed());
}

/// Диск, который чинят и ломают по ходу проверки.
pub(super) struct RepairableDisk(pub(super) Arc<std::sync::atomic::AtomicBool>);

impl ProjectWriter for RepairableDisk {
    fn write(
        &self,
        path: &std::path::Path,
        bytes: &[u8],
        over: Over,
    ) -> Result<SystemTime, crate::project_file::WriteError> {
        if !self.0.load(Ordering::Relaxed) {
            return Err(crate::project_file::WriteError::Write {
                path: path.to_owned(),
                kind: std::io::ErrorKind::PermissionDenied,
            });
        }
        AtomicProjectWriter::new().write(path, bytes, over)
    }
}

/// Записать не вышло, и человек закрыл окно, отказавшись от правок. Диск тут же починился, но передумать за человека
/// автосохранение уже не вправе.
#[test]
fn a_refusal_to_save_is_final() {
    let folder = TempDir::new("close-refused");
    let path = folder.file("film.fcreator");
    let is_well = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let mut app = saved_and_edited(&path, Box::new(RepairableDisk(is_well.clone())));
    let before = fs::read(&path).unwrap();
    is_well.store(false, Ordering::Relaxed);
    let every = Duration::from_millis(150);
    app.save.save_itself(Autosaving { is_on: true, every });
    app.request_close();
    wait_for_save(&mut app);
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    wait_for_close(&Context::default(), &mut app, 1.0);
    is_well.store(true, Ordering::Relaxed);
    std::thread::sleep(every * 3);
    assert_eq!(fs::read(&path).unwrap(), before);
}

/// Окно закрывают, а файл в это время пишет чужая программа. Окно ждёт её: спрашивать рано, а когда та дописала, терять уже нечего.
#[test]
fn closing_waits_for_a_write_the_window_did_not_start() {
    use crate::session::project::Destination;
    let folder = TempDir::new("close-foreign-save");
    let path = folder.file("film.fcreator");
    let mut app = saved_and_edited(&path, Box::new(AtomicProjectWriter::new()));
    let (host, home) = (app.controller.host().clone(), app.controller.home().clone());
    let cause = kernel::Cause::kernel();
    let foreign = home.begin_save(
        &host,
        Destination::OwnFile,
        host.project_turn(),
        None,
        cause,
    );
    let foreign = foreign.ok().unwrap();
    app.request_close();
    app.pump_save();
    assert_eq!(app.save.question(), None);
    assert!(!app.close_is_confirmed());
    foreign
        .carry_out(&host, &AtomicProjectWriter::new())
        .unwrap();
    wait_for_close(&Context::default(), &mut app, 1.0);
    let saved = load_document(&path).unwrap().document;
    assert_eq!(saved, *app.document());
}
