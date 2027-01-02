//! Согласие заменить файл: оно на ту версию, которую человек видел, и на одну попытку. Полное имя, набранное в диалоге, согласием не
//! бывает: места он выбрал свободное, и появившееся там с тех пор — чужое.
use super::{
    close::{GatedWriter, RepairableDisk, saved_and_edited},
    foreign::{asks, foreign, markers_in, save, time_is_up, writer},
    *,
};
use crate::ui::notices;
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool, mpsc},
};

/// Пока готовится запись нового проекта, под его именем появляется `theirs`. Следующей записи разрешают идти через отданный канал.
fn save_while_another_writes(path: &Path, theirs: &[u8]) -> (EditorApp, mpsc::Sender<()>) {
    let (started, writes) = mpsc::channel();
    let (proceed, permission) = mpsc::channel();
    let gated = GatedWriter {
        started,
        proceed: permission.into(),
    };
    let mut app = app_with_files(None, Some(path.to_owned()), Box::new(gated));
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    writes.recv_timeout(Duration::from_secs(2)).unwrap();
    fs::write(path, theirs).unwrap();
    proceed.send(()).unwrap();
    wait_for_save(&mut app);
    (app, proceed)
}

/// Имя выбрали свободное и целиком, с расширением. Появившийся там тем временем чужой проект цел, а о месте спросят снова.
#[test]
fn a_name_that_was_free_never_replaces_what_appeared_there() {
    let folder = TempDir::new("consent-free-name");
    let path = folder.file("film.fcreator");
    let theirs = foreign(5);
    let (app, _) = save_while_another_writes(&path, &theirs);
    assert!(fs::read(&path).unwrap() == theirs, "чужой проект затёрт");
    assert_eq!(app.document().markers().len(), 1);
    let notice = app.state.last_notice.clone().unwrap();
    assert!(notice.contains("already exists"), "{notice}");
    assert_eq!(app.save.location(), None);
}

/// Файл под этим именем был, и человек согласился его заменить. Записали туда ещё раз — это уже другая работа, и о ней спросят: заменить
/// её, открыть или сохранить своё рядом.
#[test]
fn agreeing_to_replace_a_file_is_agreeing_to_what_lay_there() {
    let folder = TempDir::new("consent-seen");
    let path = folder.file("film.fcreator");
    fs::write(&path, foreign(4)).unwrap();
    let theirs = foreign(5);
    let (mut app, proceed) = save_while_another_writes(&path, &theirs);
    assert!(fs::read(&path).unwrap() == theirs, "чужой проект затёрт");
    let context = Context::default();
    assert!(asks(&context, &mut app, notices::CHANGED_OUTSIDE_TITLE));
    // На эту версию согласились отдельно.
    proceed.send(()).unwrap();
    app.answer_file_question(FileChoice::Replace);
    wait_for_save(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    assert_eq!(markers_in(&path), 1);
}

/// А ту самую, на которую согласился, заменяют без лишних вопросов.
#[test]
fn the_file_the_person_agreed_to_replace_is_replaced() {
    let folder = TempDir::new("consent-same");
    let path = folder.file("film.fcreator");
    fs::write(&path, foreign(4)).unwrap();
    let mut app = app_with_files(None, Some(path.clone()), writer());
    edit_document(&mut app, 1.0);
    save(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    assert_eq!(markers_in(&path), 1);
}

/// «Replace it», а диск полон. Согласие ушло на эту попытку: когда место освободили, автосохранение чужого не затирает, а спрашивает снова.
#[test]
fn consent_to_replace_is_spent_by_a_failed_write() {
    let folder = TempDir::new("consent-failed");
    let path = folder.file("film.fcreator");
    let is_well = Arc::new(AtomicBool::new(true));
    let mut app = saved_and_edited(&path, Box::new(RepairableDisk(is_well.clone())));
    let theirs = foreign(5);
    fs::write(&path, &theirs).unwrap();
    save(&mut app);
    is_well.store(false, Ordering::Relaxed);
    app.answer_file_question(FileChoice::Replace);
    wait_for_save(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::SaveFailed);
    is_well.store(true, Ordering::Relaxed);
    time_is_up(&mut app);
    assert!(fs::read(&path).unwrap() == theirs, "чужая работа затёрта");
    assert!(asks(
        &Context::default(),
        &mut app,
        notices::CHANGED_OUTSIDE_TITLE
    ));
    app.answer_file_question(FileChoice::Replace);
    wait_for_save(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    assert_eq!(markers_in(&path), 2);
}
