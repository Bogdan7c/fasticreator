//! Личность проекта: у нового своя, у независимой копии другая, а обычное сохранение её не трогает.
use super::*;
use crate::model::identity::ProjectIdentity;

fn saving_to(path: &std::path::Path) -> Box<ScriptedPicker> {
    Box::new(ScriptedPicker {
        open: None,
        save: Some(path.to_path_buf()),
        save_calls: AtomicUsize::new(0),
        media: Vec::new(),
    })
}

fn in_file(path: &std::path::Path) -> ProjectIdentity {
    let loaded = load_document(path).unwrap();
    loaded.identity.expect("личность записана")
}

/// Save As в другой файл отделяет проект от прежнего. Прежний файл остаётся собой, а отмена правок личности не меняет.
#[test]
fn a_copy_in_another_file_becomes_a_project_of_its_own() {
    let directory = TempDir::new("project-identities");
    let [first, second] = ["film.fcreator", "other.fcreator"].map(|name| directory.file(name));
    let writer = || Box::new(AtomicProjectWriter::new());
    let mut app = app_with_files(None, Some(first.clone()), writer());
    let own = app.controller.identity().expect("проект назван сразу");
    assert_eq!(own.copied_from, None);
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    assert_eq!(in_file(&first), own);

    // Тот же файл через Save As — тот же проект, даже если файл успели унести.
    fs::remove_file(&first).unwrap();
    app.save.use_picker(saving_to(&first));
    app.apply_file_choice(FileMenuChoice::SaveAs);
    wait_for_save(&mut app);
    assert_eq!(
        (in_file(&first), app.controller.identity()),
        (own, Some(own))
    );

    edit_document(&mut app, 2.0);
    app.save.use_picker(saving_to(&second));
    app.apply_file_choice(FileMenuChoice::SaveAs);
    assert_eq!(app.controller.identity(), Some(own), "файла ещё нет");
    wait_for_save(&mut app);
    let copy = app.controller.identity().unwrap();
    assert_ne!(copy.id, own.id);
    assert_eq!(copy.copied_from, Some(own.id));
    assert_eq!((in_file(&first), in_file(&second)), (own, copy));

    // История общая с прежним проектом, а личность нет.
    app.controller.undo().unwrap();
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    assert_eq!(in_file(&second), copy);
}

/// Не удалась запись в другой файл — проект остался прежним и на прежнем месте.
#[test]
fn a_failed_copy_leaves_the_project_itself() {
    let directory = TempDir::new("identity-failed-copy");
    let path = directory.file("film.fcreator");
    let writer = Box::new(AtomicProjectWriter::new());
    let mut app = app_with_files(None, Some(path.clone()), writer);
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    let own = app.controller.identity();
    app.save
        .use_picker(saving_to(&directory.file("no-such-folder/film.fcreator")));
    app.apply_file_choice(FileMenuChoice::SaveAs);
    wait_for_save(&mut app);
    assert_eq!(
        app.controller.save_state(),
        SaveState::Saved,
        "прежний файл цел"
    );
    assert_eq!(app.controller.identity(), own);
    assert_eq!(app.save_flow().location(), Some(path.as_path()));
}

/// Новый проект — другой. Файл без личности получает её при открытии, и сохранять из-за этого нечего.
#[test]
fn new_and_older_projects_get_an_identity() {
    let directory = TempDir::new("identity-of-older-file");
    let path = directory.file("old.fcreator");
    let writer = || Box::new(AtomicProjectWriter::new());
    let mut app = app_with_files(Some(path.clone()), None, writer());
    crate::project_file::save_document(app.document(), &path, &AtomicProjectWriter).unwrap();
    assert_eq!(load_document(&path).unwrap().identity, None);
    let first = app.controller.identity().unwrap();
    app.apply_file_choice(FileMenuChoice::Open);
    app.wait_for_opening();
    let opened = app.controller.identity().unwrap();
    assert_ne!(opened, first);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    app.apply_file_choice(FileMenuChoice::New);
    wait_for_save(&mut app);
    let new = app.controller.identity().unwrap();
    assert!(new != opened && new != first);
}
