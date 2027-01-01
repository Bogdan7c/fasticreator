//! Оставшуюся работу человек получает обратно такой, какой её выбрал, и не поверх более свежей.
use super::{
    close::saved_and_edited,
    foreign::{foreign, markers_in, save, writer},
    left_over::Suggested,
    *,
};
use crate::{
    app::{Farewell, UnsavedAnswer},
    session::project::SafePlaces,
    ui::confirm::CopyAnswer,
};
use std::sync::{Arc, Mutex};

/// Копию выбрали и прочли, а проект сменить отказали: вышла ещё одна правка. Пока об этой правке спрашивали, под именем копии оказался чужой проект.
/// Открыть всё равно обещали ту, которую выбрали: подмену не открывают.
#[test]
fn a_refused_change_still_remembers_which_copy_was_chosen() {
    let own = TempDir::new("offered-refused");
    let places = SafePlaces::within(own.path());
    let mut app = app_with_files(None, None, writer());
    app.keep_copies_in(places.clone());
    edit_document(&mut app, 1.0);
    assert_eq!(app.end_by_system(), Farewell::Done);
    let copy = places.untold(&[]).remove(0);
    let mut next = app_with_files(None, None, writer());
    next.keep_copies_in(places);
    next.answer_copy_question(CopyAnswer::Open);
    edit_document(&mut next, 40.0);
    next.wait_for_opening();
    assert_eq!(next.save.question(), Some(PendingIntent::OpenProject));
    fs::write(&copy, foreign(5)).unwrap();
    next.apply_unsaved_answer(UnsavedAnswer::Discard);
    next.wait_for_opening();
    let open = next.controller.stored_document();
    assert_eq!(open.markers().len(), 1, "открыли подмену");
    let notice = next.state.last_notice.clone().unwrap();
    assert!(notice.contains("Could not open"), "{notice}");
}

/// Копия осталась от давней работы, а в файле с тех пор лежит более свежая. Открыть копию можно, но сохранять её поверх файла сами не
/// предлагают и говорят, что файл новее.
#[test]
fn rescued_work_is_not_aimed_at_a_newer_file() {
    for is_newer in [false, true] {
        let (folder, own) = (TempDir::new("offered-older"), TempDir::new("offered-own"));
        let path = folder.file("Trip.fcreator");
        let mut app = saved_and_edited(&path, writer());
        app.keep_copies_in(SafePlaces::within(own.path()));
        assert_eq!(app.end_by_system(), Farewell::Done);
        drop(app);
        if is_newer {
            fs::write(&path, foreign(7)).unwrap();
        }
        let mut next = app_with_files(None, None, writer());
        let offered = Arc::<Mutex<Vec<PathBuf>>>::default();
        next.save.use_picker(Box::new(Suggested {
            offered: offered.clone(),
            answer: None,
        }));
        next.keep_copies_in(SafePlaces::within(own.path()));
        next.answer_copy_question(CopyAnswer::Open);
        next.wait_for_opening();
        assert_eq!(next.document().markers().len(), 2);
        let notice = next.state.last_notice.clone().unwrap();
        save(&mut next);
        let suggested = offered.lock().unwrap().remove(0);
        assert_eq!(suggested.parent(), path.parent());
        assert_eq!(suggested == path, !is_newer, "{}", suggested.display());
        assert_eq!(notice.contains("newer"), is_newer, "{notice}");
        if is_newer {
            assert!(!suggested.exists());
            assert_eq!(markers_in(&path), 7);
        }
    }
}
