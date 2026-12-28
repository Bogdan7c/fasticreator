//! Работа, которой нет в её файле: состояние видно без вопросов, своя версия не пропадает, спасённая возвращается домой, а ту, что не
//! положить никуда, окно за человека не выбрасывает.
use super::{
    close::{answer_button, saved_and_edited, wait_for_close},
    foreign::{
        asks, close_without_saving, foreign, markers_in, save, second_window, time_is_up, writer,
    },
    *,
};
use crate::{
    app::Farewell,
    session::project::SafePlaces,
    ui::{
        confirm::{CopyAnswer, HomelessAnswer},
        notices,
    },
};
use std::{
    os::unix::fs::PermissionsExt as _,
    path::Path,
    sync::{Arc, Mutex},
};

/// Диалог сохранения, который помнит, что ему предложили.
struct Suggested {
    offered: Arc<Mutex<Vec<PathBuf>>>,
    answer: Option<PathBuf>,
}

impl FilePicker for Suggested {
    fn pick_project_to_save(&self, suggested: &Path) -> Option<PathBuf> {
        self.offered.lock().unwrap().push(suggested.to_owned());
        self.answer.clone()
    }
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        None
    }
    fn pick_media_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn pick_lut_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_font_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_video_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn pick_subtitles_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
}

fn close_folder(folder: &TempDir) {
    let closed = fs::Permissions::from_mode(0o500);
    fs::set_permissions(folder.path(), closed).unwrap();
}

/// Окно, которому работу положить некуда, и просьба системы закончить.
fn homeless(folder: &TempDir) -> EditorApp {
    let mut app = app_with_files(None, None, writer());
    app.keep_copies_in(SafePlaces::within(folder.path()));
    edit_document(&mut app, 1.0);
    close_folder(folder);
    assert_eq!(app.end_by_system(), Farewell::PersonDecides);
    assert!(!app.close_is_confirmed(), "работа есть только в памяти");
    app
}

/// Проект открыт во втором окне. Об этом видно сразу и всё время, а не после `Ctrl+S`: в шапке вместо «Unsaved changes». По щелчку
/// задают тот же вопрос. Первое окно закрыли — и надпись исчезает сама.
#[test]
fn a_file_open_elsewhere_is_seen_without_asking() {
    let folder = TempDir::new("seen-elsewhere");
    let path = folder.file("film.fcreator");
    let mut first = app_with_files(None, Some(path.clone()), writer());
    edit_document(&mut first, 1.0);
    save(&mut first);
    let mut second = second_window(&path);
    let context = Context::default();
    let label = notices::OPEN_ELSEWHERE_STATE;
    assert!(asks(&context, &mut second, label), "ещё ничего не правили");
    edit_document(&mut second, 3.0);
    let texts = run_frame(&context, &mut second, Vec::new(), 1.2);
    assert!(texts.iter().any(|text| text == label));
    assert!(!texts.iter().any(|text| text == "Unsaved changes"));
    answer_button(&context, &mut second, label, 2.0);
    wait_for_save(&mut second);
    let texts = [2.1, 2.2].map(|time| run_frame(&context, &mut second, Vec::new(), time));
    let title = notices::OPEN_ELSEWHERE_TITLE;
    assert!(texts[1].iter().any(|text| text == title), "{texts:?}");
    answer_button(&context, &mut second, "Cancel", 3.0);
    second.apply_actions(vec![EditorAction::Undo]);
    close_without_saving(&mut first);
    time_is_up(&mut second);
    let texts = run_frame(&context, &mut second, Vec::new(), 4.0);
    assert!(!texts.iter().any(|text| text == label), "файл свободен");
}

/// Замок рядом с проектом завёл другой пользователь, и прочесть его нельзя. Сказано об этом честно, а не «открыт в другом окне».
#[test]
fn a_lock_of_another_user_is_named_for_what_it_is() {
    let folder = TempDir::new("seen-locked");
    let path = folder.file("film.fcreator");
    close_without_saving(&mut saved_and_edited(&path, writer()));
    let lock = folder.file(".film.fcreator.lock");
    fs::write(&lock, "").unwrap();
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o000)).unwrap();
    let mut app = second_window(&path);
    let notice = app.state.last_notice.clone().unwrap();
    assert!(notice.contains(notices::LOCK_UNREADABLE_TITLE), "{notice}");
    let context = Context::default();
    assert!(asks(&context, &mut app, notices::LOCK_UNREADABLE_STATE));
    edit_document(&mut app, 3.0);
    save(&mut app);
    assert!(asks(
        &Context::default(),
        &mut app,
        notices::LOCK_UNREADABLE_TITLE
    ));
    assert_eq!(markers_in(&path), 1);
}

/// То же о чужой записи: вопрос закрыли, а состояние осталось на виду.
#[test]
fn a_file_changed_outside_stays_in_sight() {
    let folder = TempDir::new("seen-changed");
    let path = folder.file("film.fcreator");
    let mut app = saved_and_edited(&path, writer());
    fs::write(&path, foreign(5)).unwrap();
    save(&mut app);
    let context = Context::default();
    assert!(asks(&context, &mut app, notices::CHANGED_OUTSIDE_TITLE));
    // Кнопка отказа есть и здесь, и все четыре помещаются в окно вопроса.
    let output = answer_button(&context, &mut app, "Cancel", 2.0);
    drop(output);
    assert!(!asks(
        &Context::default(),
        &mut app,
        notices::CHANGED_OUTSIDE_TITLE
    ));
    let label = notices::CHANGED_OUTSIDE_STATE;
    assert!(asks(&Context::default(), &mut app, label));
    let context = Context::default();
    answer_button(&context, &mut app, label, 1.0);
    wait_for_save(&mut app);
    assert!(asks(
        &Context::default(),
        &mut app,
        notices::CHANGED_OUTSIDE_TITLE
    ));
}

/// Чужую версию открывают, только когда своя уже лежит копией. Копии не вышло — всё остаётся как было, и сказано почему.
#[test]
fn their_version_is_not_opened_until_ours_is_kept() {
    let (folder, own) = (TempDir::new("take-theirs"), TempDir::new("take-theirs-own"));
    let path = folder.file("film.fcreator");
    let mut app = saved_and_edited(&path, writer());
    app.keep_copies_in(SafePlaces::within(own.path()));
    let theirs = foreign(5);
    fs::write(&path, &theirs).unwrap();
    save(&mut app);
    close_folder(&own);
    close_folder(&folder);
    app.answer_file_question(FileChoice::OpenTheirs);
    wait_for_save(&mut app);
    assert_eq!(app.document().markers().len(), 2, "своё на месте");
    let notice = app.state.last_notice.clone().unwrap();
    assert!(notice.contains("could not be kept"), "{notice}");
    assert!(notice.contains("access is denied"), "{notice}");
    assert!(fs::read(&path).unwrap() == theirs);
}

/// Спасённую работу открывают из копии. Она не сохранена, и это видно; `Ctrl+S` предлагает прежнее место, а когда проект лёг туда,
/// копии больше нет. Среди недавних её тоже не бывает.
#[test]
fn rescued_work_goes_back_to_its_place() {
    let (folder, own) = (TempDir::new("rescued"), TempDir::new("rescued-own"));
    let path = folder.file("Trip.fcreator");
    let places = SafePlaces::within(own.path());
    let mut app = saved_and_edited(&path, writer());
    app.keep_copies_in(places.clone());
    assert_eq!(app.end_by_system(), Farewell::Done);
    drop(app);
    assert_eq!(markers_in(&path), 1, "автосохранение выключено");

    let mut next = app_with_files(None, None, writer());
    let offered = Arc::<Mutex<Vec<PathBuf>>>::default();
    next.save.use_picker(Box::new(Suggested {
        offered: offered.clone(),
        answer: Some(path.clone()),
    }));
    next.keep_copies_in(places.clone());
    next.answer_copy_question(CopyAnswer::Open);
    assert_eq!(next.document().markers().len(), 2);
    assert_eq!(next.controller.save_state(), SaveState::Dirty);
    assert_eq!(next.save.location(), None);
    assert_eq!(next.state.project_name, "Trip");
    assert!(next.workspace.recent_projects().is_empty());
    // Закрыть молча нельзя: своего файла у этой работы ещё нет.
    next.request_close();
    assert_eq!(next.save.question(), Some(PendingIntent::CloseWindow));
    next.apply_unsaved_answer(UnsavedAnswer::Cancel);
    save(&mut next);
    assert_eq!(*offered.lock().unwrap(), std::slice::from_ref(&path));
    assert_eq!(next.controller.save_state(), SaveState::Saved);
    assert_eq!(next.save.location(), Some(&*path));
    assert_eq!(markers_in(&path), 2);
    let left = fs::read_dir(own.file("Unsaved projects")).unwrap();
    assert_eq!(left.count(), 0, "ни копии, ни записки");
}

/// Копию открыли и опять не сохранили. Окно закрыла система — работа возвращается в ту же копию, и о ней спросят; закрыл человек —
/// копия остаётся лежать, но спрашивать больше не о чем.
#[test]
fn rescued_work_that_is_not_saved_again_is_not_multiplied() {
    for is_by_system in [true, false] {
        let own = TempDir::new("rescued-twice");
        let places = SafePlaces::within(own.path());
        let mut app = app_with_files(None, None, writer());
        app.keep_copies_in(places.clone());
        edit_document(&mut app, 1.0);
        assert_eq!(app.end_by_system(), Farewell::Done);
        let mut next = app_with_files(None, None, writer());
        next.keep_copies_in(places.clone());
        next.answer_copy_question(CopyAnswer::Open);
        edit_document(&mut next, 2.0);
        if is_by_system {
            assert_eq!(next.end_by_system(), Farewell::Done);
            let kept = places.untold(&[]);
            assert_eq!(kept.len(), 1);
            assert_eq!(markers_in(&kept[0]), 2);
        } else {
            close_without_saving(&mut next);
            assert!(places.untold(&[]).is_empty());
            let copy = own.file("Unsaved projects/Untitled.fcreator");
            assert_eq!(markers_in(&copy), 1);
        }
    }
}

/// Диск полон, и работу не положить никуда. Окно спрашивает, и каждый ответ делает ровно то, что обещает.
#[test]
fn homeless_work_is_decided_by_the_person() {
    let answers = [
        ("Cancel", HomelessAnswer::Stay),
        ("Close without saving", HomelessAnswer::CloseAnyway),
        ("Save as…", HomelessAnswer::SaveAs),
    ];
    for (label, answer) in answers {
        let (folder, elsewhere) = (TempDir::new("homeless"), TempDir::new("homeless-disk"));
        let mut app = homeless(&folder);
        let film = elsewhere.file("film.fcreator");
        app.save.use_picker(Box::new(Suggested {
            offered: Arc::default(),
            answer: Some(film.clone()),
        }));
        let context = Context::default();
        assert!(asks(&context, &mut app, notices::HOMELESS_TITLE));
        let texts = run_frame(&context, &mut app, Vec::new(), 1.2);
        assert!(texts.iter().any(|text| text == label), "{texts:?}");
        app.answer_homeless(answer);
        match answer {
            HomelessAnswer::Stay => {
                assert!(!asks(&context, &mut app, notices::HOMELESS_TITLE));
                assert_eq!(app.document().markers().len(), 1);
                assert!(!app.close_is_confirmed());
            }
            HomelessAnswer::CloseAnyway => {
                wait_for_close(&context, &mut app, 2.0);
            }
            HomelessAnswer::SaveAs => {
                wait_for_save(&mut app);
                wait_for_close(&context, &mut app, 2.0);
                assert_eq!(markers_in(&film), 1);
            }
        }
    }
}
