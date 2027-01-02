//! Вопрос о спасённой работе говорит и то, чего редактор не узнал: файл молчит, папка не ответила, прежний ответ не прочёлся. Кнопка об этом говорит тоже.
use super::{
    foreign::{asks, save, writer},
    *,
};
use crate::{
    app::Farewell,
    session::project::{Lifetime, SafePlaces, Step, slow_file::SlowFile},
    ui::{confirm::CopyAnswer, notices},
};
use std::{
    path::Path,
    sync::{Arc, Condvar, Mutex},
    time::Instant,
};

const PATIENCE: Duration = Duration::from_secs(60);

/// Прошлый запуск сохранил проект, поправил его и ушёл, оставив копию. В ней есть то, чего в файле нет.
fn left_a_copy(path: &Path, places: &SafePlaces) -> PathBuf {
    let mut app = app_with_files(None, Some(path.to_owned()), writer());
    app.keep_copies_in(places.clone());
    edit_document(&mut app, 1.0);
    save(&mut app);
    edit_document(&mut app, 2.0);
    assert_eq!(app.end_by_system(), Farewell::Done);
    drop(app);
    places.untold(&[]).remove(0)
}

fn words(app: &EditorApp) -> (String, &'static str) {
    (app.left_over.question_text(), app.left_over.open_label())
}

fn until(app: &mut EditorApp, what: &str, is_so: impl Fn(&EditorApp) -> bool) {
    let until = Instant::now() + PATIENCE;
    while !is_so(app) {
        assert!(Instant::now() < until, "так и нет: {what}");
        app.follow_left_over();
        app.pump_save();
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Файл проекта молчит, и новее ли он копии, неизвестно. Об этом сказано в вопросе и на кнопке, а открытой копии не дают прежнего имени: под ним может лежать работа поновее.
#[test]
fn a_silent_project_file_is_named_in_the_question() {
    let (folder, own) = (TempDir::new("doubt-file"), TempDir::new("doubt-file-own"));
    let path = folder.file("film.fcreator");
    let places = SafePlaces::within(own.path());
    let copy = left_a_copy(&path, &places);
    let inside = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let slow = SlowFile::at(path.clone(), inside);
    let mut next = app_with_files(None, None, writer());
    let hurried = places.waits_for_places(Duration::from_millis(200));
    next.keep_copies_in(hurried);
    let (text, open) = words(&next);
    assert!(
        text.contains("\u{201c}film\u{201d} could not be read"),
        "{text}"
    );
    assert_eq!(open, notices::OPEN_COPY_ANYWAY);
    let context = Context::default();
    assert!(asks(&context, &mut next, notices::KEPT_COPY_TITLE));
    assert!(asks(&context, &mut next, notices::OPEN_COPY_ANYWAY));
    next.answer_copy_question(CopyAnswer::Open);
    next.wait_for_opening();
    assert_eq!(next.document().markers().len(), 2);
    let notice = next.state.last_notice.clone().unwrap();
    assert!(
        notice.contains(notices::RESCUED_MAY_BE_OLDER_HINT),
        "{notice}"
    );
    assert_eq!(next.state.project_name, notices::rescued_name("film"));
    assert!(copy.exists());
    slow.while_it_is_read(|| ());
}

/// Та же копия, а файл ответил: сомневаться не в чем, и слова обычные.
#[test]
fn an_answer_that_came_later_takes_the_doubt_away() {
    let (folder, own) = (TempDir::new("doubt-later"), TempDir::new("doubt-later-own"));
    let path = folder.file("film.fcreator");
    let places = SafePlaces::within(own.path());
    left_a_copy(&path, &places);
    let inside = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let slow = SlowFile::at(path, inside);
    let mut next = app_with_files(None, None, writer());
    next.keep_copies_in(places.waits_for_places(Duration::from_millis(200)));
    assert_eq!(words(&next).1, notices::OPEN_COPY_ANYWAY);
    slow.while_it_is_read(|| ());
    until(&mut next, "файл ответил", |app| {
        !app.left_over.is_searching()
    });
    let (text, open) = words(&next);
    assert!(!text.contains("could not be read"), "{text}");
    assert_eq!(open, notices::OPEN_COPY);
    assert_eq!(next.left_over.offered().unwrap().len(), 1);
}

/// Личная папка молчит, а в другой нашлась копия. Открыть её можно, но кнопка говорит, что новее может лежать там, где ещё не посмотрели.
#[test]
fn the_button_warns_while_a_folder_is_silent() {
    let (folder, own, shared) = (
        TempDir::new("doubt-folder"),
        TempDir::new("doubt-folder-own"),
        TempDir::new("doubt-folder-shared"),
    );
    let path = folder.file("film.fcreator");
    let only_shared = SafePlaces::of(None, [shared.path().to_owned()]).that_live(Lifetime::Lasting);
    left_a_copy(&path, &only_shared);
    let both = SafePlaces::of(Some(own.path().to_owned()), [shared.path().to_owned()]);
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (waits, sleeping) = (gate.clone(), own.path().to_owned());
    let both = both.that_live(Lifetime::Lasting).on_disk(
        || PATIENCE,
        move |step, place| {
            if step == Step::Search && place.starts_with(&sleeping) {
                let (is_open, opened) = &*waits;
                let is_open = is_open.lock().unwrap();
                let closed = |is_open: &mut bool| !*is_open;
                drop(opened.wait_timeout_while(is_open, PATIENCE, closed));
            }
            Ok(())
        },
    );
    let mut next = app_with_files(None, None, writer());
    next.keep_copies_in(both.waits_for_places(Duration::from_millis(200)));
    let (text, open) = words(&next);
    assert!(text.contains("in one more folder"), "{text}");
    assert_eq!(open, notices::OPEN_COPY_ANYWAY);
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    until(&mut next, "папка ответила", |app| {
        !app.left_over.is_searching()
    });
    assert_eq!(words(&next).1, notices::OPEN_COPY);
}

/// Работа в файле, а копию убрать не успели. Следующий запуск просит диск подтвердить файл, прежде чем её убрать, и диск этот еле дышит. Окна это не касается: оно открывается и рисует, а уберут
/// копию, когда диск ответит.
#[test]
fn a_launch_does_not_wait_for_the_disk_to_confirm_a_file() {
    let (folder, own) = (TempDir::new("doubt-sync"), TempDir::new("doubt-sync-own"));
    let path = folder.file("film.fcreator");
    let places = SafePlaces::within(own.path());
    let mut app = app_with_files(None, Some(path.clone()), writer());
    app.keep_copies_in(places.clone());
    edit_document(&mut app, 1.0);
    app.save.copy_is_due();
    wait_for_save(&mut app);
    let copy = places.untold(&[]).remove(0);
    let bytes = fs::read(&copy).unwrap();
    save(&mut app);
    app.controller.home().wait_until_tidy();
    drop(app);
    fs::write(&copy, bytes).unwrap();
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let asked = Arc::<Mutex<usize>>::default();
    let (waits, asks) = (gate.clone(), asked.clone());
    let slow = places.clone().on_disk(
        || PATIENCE,
        move |step, _| {
            if step == Step::Confirm {
                *asks.lock().unwrap() += 1;
                let (is_open, opened) = &*waits;
                let is_open = is_open.lock().unwrap();
                let closed = |is_open: &mut bool| !*is_open;
                drop(opened.wait_timeout_while(is_open, PATIENCE, closed));
            }
            Ok(())
        },
    );
    let mut next = app_with_files(None, None, writer());
    next.workspace.remember_project(&path);
    let began = Instant::now();
    next.keep_copies_in(slow.clone());
    for frame in 0..3 {
        run_frame(&Context::default(), &mut next, Vec::new(), f64::from(frame));
    }
    assert!(began.elapsed() < PATIENCE / 3, "окно ждало диска");
    assert!(next.left_over.to_be_offered().is_empty(), "работа в файле");
    until(&mut next, "диск спросили", |_| {
        *asked.lock().unwrap() > 0
    });
    assert!(copy.exists(), "убрали, не дождавшись диска");
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    slow.wait_until_tidied();
    assert!(!copy.exists());
}
