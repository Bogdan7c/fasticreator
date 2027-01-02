//! Номер, который объекту уже выдали, другому не достаётся и после закрытия проекта. Человеку об этом не говорят: его работа и так
//! в файле.
use super::{close::GatedWriter, *};
use crate::model::ids::MarkerId;
use std::sync::{Arc, atomic::AtomicBool, mpsc};

/// Проект в файле, а маркер, который поставили после, отменён.
fn saved_and_undone(name: &str) -> (TempDir, PathBuf, EditorApp, MarkerId) {
    let directory = TempDir::new(name);
    let path = directory.file("film.fcreator");
    let writer = Box::new(AtomicProjectWriter::new());
    let mut app = app_with_files(None, Some(path.clone()), writer);
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    edit_document(&mut app, 2.0);
    let markers = app.document().markers().iter();
    let issued = markers.map(|marker| marker.id()).max().unwrap();
    app.controller.undo().unwrap();
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    (directory, path, app, issued)
}

/// Открывает файл и ставит в нём маркер: какой номер он получит.
fn next_marker(path: &std::path::Path) -> MarkerId {
    let opened = load_document(path).unwrap().document;
    let known: Vec<MarkerId> = opened.markers().iter().map(|marker| marker.id()).collect();
    let mut app = EditorApp::for_tests(AppConfig::default());
    app.replace_document(opened, DocumentOrigin::New);
    edit_document(&mut app, 3.0);
    let mut markers = app.document().markers().iter().map(|marker| marker.id());
    markers.find(|id| !known.contains(id)).unwrap()
}

#[test]
fn closing_keeps_the_numbers_without_a_question() {
    let (_directory, path, mut app, issued) = saved_and_undone("numbers-on-close");
    assert_eq!(next_marker(&path), issued, "в файле счёт пока прежний");
    app.request_close();
    assert_eq!(app.save.question(), None);
    wait_for_save(&mut app);
    assert!(app.save.take_close_approval(), "окно закрывается само");
    assert!(next_marker(&path) > issued);
}

#[test]
fn a_new_project_waits_for_the_numbers_of_the_old_one() {
    let (_directory, path, mut app, issued) = saved_and_undone("numbers-on-new");
    app.apply_file_choice(FileMenuChoice::New);
    assert_eq!(app.save.question(), None);
    wait_for_save(&mut app);
    assert!(app.document().markers().is_empty(), "открыт новый проект");
    assert!(next_marker(&path) > issued);
}

/// Не записалось — закрывать всё равно можно: содержимое в файле прежнее.
#[test]
fn a_failed_write_of_the_numbers_does_not_hold_the_window() {
    let (directory, path, mut app, issued) = saved_and_undone("numbers-unwritable");
    let allow = |mode| {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(mode)).unwrap();
    };
    allow(0o500);
    app.request_close();
    wait_for_save(&mut app);
    allow(0o700);
    assert_eq!(app.save.question(), None);
    assert!(app.save.take_close_approval());
    assert_eq!(next_marker(&path), issued, "запись всё-таки прошла");
}

/// Пока проект был открыт, файл поменяла другая программа, а то и вовсе убрали. Ради счёта номеров редактор не пишет поверх чужой работы и не заводит файл заново: его дело — спросить.
#[test]
fn numbers_are_not_written_into_what_is_not_ours() {
    for is_removed in [false, true] {
        let (_directory, path, mut app, _issued) = saved_and_undone("numbers-foreign");
        // Счёт в чужом файле такой же, каким был в нашем: дописанный сразу виден.
        let mut foreign = load_document(&path).unwrap().document;
        let square = crate::model::settings::FrameSize::new(1080, 1080).unwrap();
        foreign.set_settings(foreign.settings().with_frame_size(square));
        let foreign = crate::project_file::encode(&foreign).unwrap();
        if is_removed {
            fs::remove_file(&path).unwrap();
        } else {
            fs::write(&path, &foreign).unwrap();
        }
        app.request_close();
        wait_for_save(&mut app);
        assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
        app.apply_unsaved_answer(UnsavedAnswer::Discard);
        wait_for_save(&mut app);
        assert!(app.save.take_close_approval());
        let left = fs::read(&path).ok();
        assert_eq!(left, (!is_removed).then_some(foreign));
    }
}

/// Пишет исправно, пока её не испортят, и считает попытки.
struct BreakingWriter {
    is_broken: Arc<AtomicBool>,
    attempts: Arc<AtomicUsize>,
}

impl ProjectWriter for BreakingWriter {
    fn write(
        &self,
        path: &std::path::Path,
        bytes: &[u8],
        over: Grounds<'_>,
    ) -> Result<SystemTime, crate::project_file::WriteError> {
        self.attempts.fetch_add(1, Ordering::Relaxed);
        if self.is_broken.load(Ordering::Relaxed) {
            let writer = FakeWriter::failing(std::io::ErrorKind::PermissionDenied);
            return writer.write(path, bytes, over);
        }
        AtomicProjectWriter::new().write(path, bytes, over)
    }
}

/// Автосохранение включено, а файл стал недоступен. Работа человека в нём лежит, поэтому окно не мигает, не жалуется и не
/// пробует снова каждые полминуты.
#[test]
fn a_failed_count_is_not_shown_and_not_repeated() {
    let directory = TempDir::new("numbers-quiet");
    let path = directory.file("film.fcreator");
    let (is_broken, attempts) = (Arc::default(), Arc::default());
    let writer = BreakingWriter {
        is_broken: Arc::clone(&is_broken),
        attempts: Arc::clone(&attempts),
    };
    let mut app = app_with_files(None, Some(path), Box::new(writer));
    let context = Context::default();
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    for _ in 0..3 {
        run_frame(&context, &mut app, Vec::new(), 101.0);
    }
    is_broken.store(true, Ordering::Relaxed);
    attempts.store(0, Ordering::Relaxed);
    for round in 1..=2_usize {
        edit_document(&mut app, 2.0);
        app.controller.undo().unwrap();
        app.state.last_notice = None;
        // Полминуты проходит трижды.
        for step in 0..4 {
            let now = 100.0 + (round * 4 + step) as f64 * 31.0;
            let shown = run_frame(&context, &mut app, Vec::new(), now);
            let label = crate::ui::notices::save_state_label(SaveState::Saved);
            assert!(shown.iter().any(|text| text == label), "{shown:?}");
            assert_eq!(app.controller.save_state(), SaveState::Saved);
            assert_eq!(app.state.last_notice, None);
            app.save_flow().time_is_up();
            wait_for_save(&mut app);
        }
        assert_eq!(
            attempts.load(Ordering::Relaxed),
            round,
            "одна попытка на счёт"
        );
    }
}

/// Пока дописывается счёт, человек правит и сохраняет: ему не отвечают «уже сохраняется», и в файл ложится его работа.
#[test]
fn a_person_saves_while_the_numbers_are_written() {
    let directory = TempDir::new("numbers-and-save");
    let path = directory.file("film.fcreator");
    let (started, writes) = mpsc::channel();
    let (proceed, permission) = mpsc::channel();
    let writer = GatedWriter {
        started,
        proceed: permission.into(),
    };
    let mut app = app_with_files(None, Some(path.clone()), Box::new(writer));
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    proceed.send(()).unwrap();
    wait_for_save(&mut app);
    edit_document(&mut app, 2.0);
    app.controller.undo().unwrap();
    writes.recv_timeout(Duration::from_secs(2)).unwrap();

    app.request_close();
    app.pump_until("счёт дописывают", |_| {
        writes.try_recv().is_ok()
    });
    assert!(!app.save.take_close_approval(), "счёт ещё пишется");
    edit_document(&mut app, 3.0);
    app.apply_file_choice(FileMenuChoice::Save);
    assert!(app.controller.save_in_progress(), "просьбу человека взяли");
    proceed.send(()).unwrap();
    proceed.send(()).unwrap();
    wait_for_save(&mut app);
    assert_eq!(load_document(&path).unwrap().document, *app.document());
    assert_eq!(app.document().markers().len(), 2);
    assert_eq!(app.save.question(), None);
    assert!(
        app.save.take_close_approval(),
        "окно закрывают после записи"
    );
}
