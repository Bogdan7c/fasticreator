//! Тот, кто пишет файл, споткнулся посреди дела. Тишиной это не кончается: человеку говорят «не вышло», файл не остаётся занят навсегда, окно закрывается, а следующая просьба
//! исполняется.
use super::{
    foreign::{markers_in, save},
    *,
};
use crate::{
    app::UnsavedAnswer,
    session::project::{PendingIntent, SafePlaces, Step},
};
use std::{
    panic::resume_unwind,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const FELL: &str = "the editor itself failed on it";

/// Пишет на диск, а пока велено — падает вместо этого.
#[derive(Clone, Default)]
struct Falling(Arc<AtomicBool>);

impl Falling {
    fn falls(&self, does: bool) {
        self.0.store(does, Ordering::Release);
    }
}

impl ProjectWriter for Falling {
    fn write(
        &self,
        path: &Path,
        bytes: &[u8],
        over: Grounds<'_>,
    ) -> Result<SystemTime, crate::project_file::WriteError> {
        if self.0.load(Ordering::Acquire) {
            resume_unwind(Box::new("пишущий упал"));
        }
        AtomicProjectWriter::new().write(path, bytes, over)
    }
}

/// Проект с одной меткой в файле. Следующая запись упадёт.
fn about_to_fall(folder: &TempDir) -> (EditorApp, Falling, PathBuf) {
    let (falling, path) = (Falling::default(), folder.file("film.fcreator"));
    let mut app = app_with_files(None, Some(path.clone()), Box::new(falling.clone()));
    app.keep_copies_in(SafePlaces::within(folder.path()));
    edit_document(&mut app, 1.0);
    save(&mut app);
    edit_document(&mut app, 2.0);
    falling.falls(true);
    (app, falling, path)
}

fn notice(app: &mut EditorApp) -> String {
    app.state.last_notice.take().unwrap_or_default()
}

/// Упала запись, о которой просил человек, и та, что началась сама. Обе кончаются отказом, прежний файл цел, страховочная копия ложится, а следующее сохранение доходит.
#[test]
fn a_write_that_falls_is_told_about_and_the_next_one_works() {
    for is_by_hand in [true, false] {
        let folder = TempDir::new("fallen");
        let (mut app, falling, path) = about_to_fall(&folder);
        app.state.last_notice = None;
        match is_by_hand {
            true => app.apply_file_choice(FileMenuChoice::Save),
            false => app.save.time_is_up(),
        }
        wait_for_save(&mut app);
        let told = notice(&mut app);
        assert!(told.contains(FELL), "{told}");
        assert!(!app.save.is_writing() && !app.controller.save_in_progress());
        assert_eq!(app.controller.save_state(), SaveState::SaveFailed);
        assert_eq!(markers_in(&path), 1);
        app.save.copy_is_due();
        wait_for_save(&mut app);
        let copy = folder.file("Unsaved projects").join("film.fcreator");
        assert_eq!(markers_in(&copy), 2, "писаря больше нет");
        falling.falls(false);
        save(&mut app);
        assert_eq!(notice(&mut app), "Project saved.");
        assert_eq!(markers_in(&path), 2);
    }
}

/// Окно закрывают с сохранением, а запись упала. Вопрос возвращается, окно не ждёт ответа, которого не будет, и от правок можно отказаться.
#[test]
fn closing_over_a_fallen_write_asks_again() {
    let folder = TempDir::new("fallen-closing");
    let (mut app, _falling, path) = about_to_fall(&folder);
    app.request_close();
    app.apply_unsaved_answer(UnsavedAnswer::Save);
    wait_for_save(&mut app);
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    assert!(app.save.take_close_approval());
    assert_eq!(markers_in(&path), 1);
}

/// Не упало, а пропало всё: поток, который пишет, ушёл молча. Окно узнаёт об этом по концу канала, не показывает «сохраняется» вечно, на каждую просьбу отвечает прямо и даёт себя
/// закрыть.
#[test]
fn a_lost_scribe_is_not_waited_for() {
    let folder = TempDir::new("fallen-lost");
    let (mut app, falling, path) = about_to_fall(&folder);
    falling.falls(false);
    app.state.last_notice = None;
    app.save.scribe_vanishes();
    wait_for_save(&mut app);
    let lost = "can no longer save";
    assert!(notice(&mut app).contains(lost));
    app.apply_file_choice(FileMenuChoice::Save);
    assert!(notice(&mut app).contains(lost));
    app.request_close();
    app.apply_unsaved_answer(UnsavedAnswer::Save);
    wait_for_save(&mut app);
    assert!(notice(&mut app).contains(lost));
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    assert!(app.save.take_close_approval());
    assert_eq!(markers_in(&path), 1);
}

/// Споткнулись на страховочной копии. Человек видит, что её нет, а следующая ложится как ни в чём не бывало.
#[test]
fn a_copy_that_falls_is_not_passed_over() {
    let folder = TempDir::new("fallen-copy");
    let (mut app, falling, _) = about_to_fall(&folder);
    falling.falls(false);
    let places = SafePlaces::within(folder.path());
    // Писарь смотрит на часы, только пока ждёт: диск отвечает не сразу.
    let falls = || resume_unwind(Box::new("споткнулся, пока ждал"));
    let is_slow = |step: Step, _: &Path| {
        if step == Step::Copy {
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    };
    app.keep_copies_in(places.clone().on_disk(falls, is_slow));
    app.state.last_notice = None;
    app.save.copy_is_due();
    wait_for_save(&mut app);
    let told = notice(&mut app);
    assert!(told.contains(FELL), "{told}");
    let (host, home) = (app.controller.host(), app.controller.home());
    assert!(home.is_homeless(host));
    places.wait_for_late_copies();
    home.keep_copies_in(places.clone());
    app.save.copy_is_due();
    wait_for_save(&mut app);
    assert!(!app.controller.home().is_homeless(app.controller.host()));
    assert_eq!(markers_in(&places.untold(&[])[0]), 2);
}
