//! Номер, который объекту уже выдали, другому не достаётся и после закрытия проекта. Человеку об этом не говорят: его работа и так
//! в файле.
use super::*;
use crate::model::ids::MarkerId;

/// Проект в файле, а маркер, который поставили после, отменён.
fn saved_and_undone(name: &str) -> (TempDir, PathBuf, EditorApp, MarkerId) {
    let directory = TempDir::new(name);
    let path = directory.file("film.fcreator");
    let writer = Box::new(AtomicProjectWriter::new());
    let mut app = app_with_files(None, Some(path.clone()), writer);
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save, 0.0);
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
    app.apply_file_choice(FileMenuChoice::New, 0.0);
    assert_eq!(app.save.question(), None);
    wait_for_save(&mut app);
    assert!(app.document().markers().is_empty(), "открыт новый проект");
    assert!(next_marker(&path) > issued);
}

/// Не записалось — закрывать всё равно можно: содержимое в файле прежнее.
#[test]
fn a_failed_write_of_the_numbers_does_not_hold_the_window() {
    let (directory, _path, mut app, _issued) = saved_and_undone("numbers-unwritable");
    std::fs::remove_dir_all(directory.path()).unwrap();
    app.request_close();
    wait_for_save(&mut app);
    assert_eq!(app.save.question(), None);
    assert!(app.save.take_close_approval());
}
