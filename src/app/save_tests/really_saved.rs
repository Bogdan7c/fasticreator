//! «Сохранено» значит «на диске сейчас лежит наша работа». Файл проекта подменяют и удаляют мимо редактора, и молча он об этом не узнаёт только до первого вопроса: сохранить, закрыть, открыть
//! другой, закончить.
use super::{
    close::saved_and_edited,
    foreign::{asks, foreign, last_event, markers_in, save, writer},
    left_over::Suggested,
    *,
};
use crate::{
    app::{Farewell, UnsavedAnswer, close::Closing, variant_panel_tests::neighbour_within},
    session::project::SafePlaces,
    ui::notices,
};
use document::disk::watched::pretend_another_disk;
use protocol::{Action, OperationId, Request, RequestId, ServerMessage};
use std::{path::Path, sync::Arc, time::Instant};

const PATIENCE: Duration = Duration::from_secs(60);

/// Проект записан с двумя метками, и правок поверх записи нет. Копий при нём тоже: всё, что было, лежит в файле.
pub(super) fn saved(path: &Path, own: &TempDir) -> (EditorApp, SafePlaces) {
    let mut app = saved_and_edited(path, writer());
    let places = SafePlaces::within(own.path());
    app.keep_copies_in(places.clone());
    save(&mut app);
    app.controller.home().wait_until_tidy();
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    assert!(places.untold(&[]).is_empty());
    (app, places)
}

fn closes(app: &mut EditorApp) -> Closing {
    let until = Instant::now() + PATIENCE;
    let mut closing = app.close_is_asked();
    while closing == Closing::Underway {
        assert!(Instant::now() < until, "окно не закрывается");
        std::thread::sleep(Duration::from_millis(1));
        closing = app.follow_closing();
    }
    closing
}

/// Файл удалили. Ctrl+S пишет его заново, а не уверяет, что сохранять нечего.
#[test]
fn a_deleted_file_is_written_again() {
    let (folder, own) = (TempDir::new("gone-save"), TempDir::new("gone-save-own"));
    let path = folder.file("film.fcreator");
    let (mut app, _) = saved(&path, &own);
    fs::remove_file(&path).unwrap();
    save(&mut app);
    assert_eq!(markers_in(&path), 2);
    assert_eq!(app.state.last_notice.as_deref(), Some("Project saved."));
    // Файл на месте и наш — вот теперь сохранять нечего.
    let print = fs::metadata(&path).unwrap().modified().unwrap();
    save(&mut app);
    assert_eq!(
        app.state.last_notice.as_deref(),
        Some("No changes to save.")
    );
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), print);
}

/// То же, а окно свернули сразу после нажатия, и кадров больше нет. Просьбу приняли — файл всё равно ложится на место.
#[test]
fn a_deleted_file_is_written_again_without_a_single_frame() {
    let (folder, own) = (TempDir::new("gone-hidden"), TempDir::new("gone-hidden-own"));
    let path = folder.file("film.fcreator");
    let (mut app, _) = saved(&path, &own);
    fs::remove_file(&path).unwrap();
    app.apply_file_choice(FileMenuChoice::Save);
    let until = Instant::now() + PATIENCE;
    while app.save.is_writing() {
        assert!(Instant::now() < until, "просьба не дошла до конца");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(markers_in(&path), 2);
}

/// Файл подменили, а правок поверх записи нет. Ctrl+S спрашивает о чужом файле, как спросил бы и с правками.
#[test]
fn a_replaced_file_is_asked_about_even_without_edits() {
    let (folder, own) = (TempDir::new("theirs-save"), TempDir::new("theirs-save-own"));
    let path = folder.file("film.fcreator");
    let (mut app, _) = saved(&path, &own);
    fs::write(&path, foreign(5)).unwrap();
    save(&mut app);
    assert!(app.save.stuck().is_some(), "о чужом файле промолчали");
    let context = Context::default();
    assert!(asks(&context, &mut app, notices::CHANGED_OUTSIDE_TITLE));
    assert_eq!(markers_in(&path), 5);
}

/// Чужую версию открывают, а своя, пусть и без правок, больше нигде не лежит. Её обещали сберечь копией — она и лежит.
#[test]
fn opening_their_version_keeps_ours_even_without_edits() {
    let (folder, own) = (TempDir::new("theirs-open"), TempDir::new("theirs-open-own"));
    let path = folder.file("film.fcreator");
    let (mut app, places) = saved(&path, &own);
    fs::write(&path, foreign(5)).unwrap();
    save(&mut app);
    app.answer_file_question(FileChoice::OpenTheirs);
    app.pump_until("чужая версия открыта", |app| {
        app.document().markers().len() == 5
    });
    app.controller.home().wait_until_tidy();
    app.pump_save();
    let kept = places.untold(&[path]);
    assert_eq!(kept.len(), 1, "своя версия пропала");
    assert_eq!(markers_in(&kept[0]), 2);
    assert_eq!(app.state.notice_detail(), kept[0].to_str());
}

/// То же просит чужая программа: `keep_copy` бережёт и ту работу, которую до подмены считали сохранённой.
#[test]
fn a_program_keeps_a_copy_of_work_that_left_its_file() {
    let (folder, own) = (TempDir::new("theirs-door"), TempDir::new("theirs-door-own"));
    let path = folder.file("film.fcreator");
    let (mut app, places) = saved(&path, &own);
    fs::write(&path, foreign(5)).unwrap();
    let (session, link) = neighbour_within(&mut app, &[folder.path()]);
    let asks_to_open = |unsaved: &str, number: u64| {
        Request::Act(Action {
            operation: OperationId::new(format!("open-{number}")).unwrap(),
            seen: Some(last_event((&session, link))),
            action: "project.open".to_owned(),
            input: serde_json::json!({ "path": path, "unsaved": unsaved }),
        })
    };
    let mut answer = |request: Request, number| {
        let (session, asked) = (session.clone(), Instant::now());
        let asking = std::thread::spawn(move || session.handle(link, RequestId(number), request));
        while !asking.is_finished() {
            assert!(asked.elapsed() < PATIENCE, "программе не ответили");
            app.pump_save();
            app.follow_door(&Context::default());
            std::thread::sleep(Duration::from_millis(1));
        }
        asking.join().unwrap()
    };
    let refused = answer(asks_to_open("refuse", 1), 1);
    let ServerMessage::Refused { refusal, .. } = &refused else {
        panic!("работу потеряли молча: {refused:?}");
    };
    assert_eq!(refusal.reason.as_deref(), Some("project.unsaved"));
    let done = answer(asks_to_open("keep_copy", 2), 2);
    let ServerMessage::Done { output, .. } = &done else {
        panic!("{done:?}");
    };
    let kept = PathBuf::from(output["kept_copy"].as_str().expect("копии не назвали"));
    assert_eq!(markers_in(&kept), 2);
    assert_eq!(places.untold(&[]), [kept]);
}

/// Закрывают окно, открывают другой проект и начинают новый, а файл чужой или его нет. Молча с последней копией работы не расстаются.
#[test]
fn leaving_a_project_that_left_its_file_asks_first() {
    let deletes: fn(&Path) = |path| fs::remove_file(path).unwrap();
    let replaces: fn(&Path) = |path| fs::write(path, foreign(5)).unwrap();
    for (what, happens) in [("удалили", deletes), ("подменили", replaces)] {
        let (folder, own) = (TempDir::new("leaves"), TempDir::new("leaves-own"));
        let path = folder.file("film.fcreator");
        let (mut app, places) = saved(&path, &own);
        happens(&path);
        assert_eq!(closes(&mut app), Closing::PersonDecides, "{what}");
        assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
        app.apply_unsaved_answer(UnsavedAnswer::Cancel);
        assert_eq!(app.follow_closing(), Closing::NotAsked);
        app.apply_file_choice(FileMenuChoice::New);
        wait_for_save(&mut app);
        assert_eq!(
            app.save.question(),
            Some(PendingIntent::NewProject),
            "{what}"
        );
        assert_eq!(app.document().markers().len(), 2);
        app.apply_unsaved_answer(UnsavedAnswer::Discard);
        wait_for_save(&mut app);
        assert_eq!(app.document().markers().len(), 0);
        assert!(places.untold(&[]).is_empty(), "от неё отказались");
    }
}

/// Проект сохраняет себя сам, а файл удалили. Закрывают окно — и он просто записан заново: спрашивать не о чем.
#[test]
fn autosave_writes_a_deleted_file_before_the_window_closes() {
    let (folder, own) = (TempDir::new("leaves-auto"), TempDir::new("leaves-auto-own"));
    let path = folder.file("film.fcreator");
    let (mut app, _) = saved(&path, &own);
    app.save.save_itself(Autosaving {
        is_on: true,
        every: Duration::from_secs(600),
    });
    fs::remove_file(&path).unwrap();
    assert_eq!(closes(&mut app), Closing::Done);
    assert_eq!(markers_in(&path), 2);
}

/// Система просит закончить, и спрашивать некогда. Работа, которой в файле больше нет, ложится копией, и о ней спросят.
#[test]
fn the_end_of_the_session_keeps_work_that_left_its_file() {
    let (folder, own) = (TempDir::new("ends"), TempDir::new("ends-own"));
    let path = folder.file("film.fcreator");
    let (mut app, places) = saved(&path, &own);
    fs::write(&path, foreign(5)).unwrap();
    assert_eq!(app.end_by_system(), Farewell::Done);
    drop(app);
    let kept = places.untold(std::slice::from_ref(&path));
    assert_eq!(kept.len(), 1, "работа пропала");
    assert_eq!(markers_in(&kept[0]), 2);
    assert_eq!(markers_in(&path), 5);
}

/// Чужую запись отменили, и в файле снова наша. Спрашивать больше не о чем.
#[test]
fn a_file_that_came_back_is_saved_again() {
    let (folder, own) = (TempDir::new("back"), TempDir::new("back-own"));
    let path = folder.file("film.fcreator");
    let (mut app, _) = saved(&path, &own);
    let ours = fs::read(&path).unwrap();
    fs::write(&path, foreign(5)).unwrap();
    save(&mut app);
    assert!(app.save.stuck().is_some());
    app.answer_file_question(FileChoice::Later);
    assert_ne!(app.controller.save_state(), SaveState::Saved);
    fs::write(&path, ours).unwrap();
    app.save.ask_about_file();
    wait_for_save(&mut app);
    // Документ с файлом сверяет обход, и отвечает он не сразу.
    app.pump_until("снова сохранён", |app| {
        app.controller.look();
        app.controller.save_state() == SaveState::Saved
    });
    assert_eq!(closes(&mut app), Closing::Done);
}

/// Диск с проектом отключили, и на его месте пустая папка. Заводить проект в ней заново нельзя: человек думал бы, что всё записано на его диск. Копии остаются, а диск вернулся — и
/// сохраняют на него.
#[test]
fn a_disk_that_was_disconnected_is_not_replaced_by_an_empty_folder() {
    let (folder, own) = (TempDir::new("unplugged"), TempDir::new("unplugged-own"));
    let path = folder.file("film.fcreator");
    let (mut app, places) = saved(&path, &own);
    let ours = fs::read(&path).unwrap();
    edit_document(&mut app, 3.0);
    app.save.copy_is_due();
    wait_for_save(&mut app);
    fs::remove_file(&path).unwrap();
    let elsewhere = pretend_another_disk(&folder.path().canonicalize().unwrap());
    app.state.last_notice = None;
    save(&mut app);
    let notice = app.state.last_notice.clone().unwrap();
    assert!(notice.contains("is not connected"), "{notice}");
    assert!(!path.exists(), "проект завели в пустой папке");
    assert_ne!(app.controller.save_state(), SaveState::Saved);
    app.controller.home().wait_until_tidy();
    let kept = places.untold(&[]);
    assert_eq!(markers_in(&kept[0]), 3, "копию убрали");
    // Человек выбирает место сам — это другое дело.
    let other = own.file("other.fcreator");
    app.save.use_picker(Box::new(Suggested {
        offered: Arc::default(),
        answer: Some(other.clone()),
    }));
    app.apply_file_choice(FileMenuChoice::SaveAs);
    wait_for_save(&mut app);
    assert_eq!(markers_in(&other), 3);
    drop(elsewhere);
    fs::write(&path, ours).unwrap();
}
