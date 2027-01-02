//! Копия — последнее, что есть у человека, а зависший диск — не повод держать окно. Каждая проверка здесь о работе, которую редактор однажды
//! терял, затирал или держал в заложниках.
use super::{
    asked::another_marks,
    close::{GatedWriter, saved_and_edited, wait_for_close},
    foreign::{foreign, markers_in, neighbour_saves_as, save, writer},
    *,
};
use crate::{
    app::UnsavedAnswer,
    project_file::save_document,
    session::project::{SafePlaces, slow_file::SlowFile},
    ui::confirm::CopyAnswer,
};
use std::{
    path::Path,
    sync::{Mutex, mpsc},
};

/// Дольше этого окно на одном деле не стоит: иначе оно ждёт диска.
const AT_ONCE: Duration = Duration::from_secs(10);

/// Делает `act` в потоке окна. Не вышло быстро — будит тех, кто повис на `pipes`, и проверка падает, а не висит вечно.
fn without_waiting<T>(pipes: &[PathBuf], act: impl FnOnce() -> T) -> T {
    let (tell, told) = mpsc::channel::<()>();
    let pipes = pipes.to_vec();
    let watching = std::thread::spawn(move || {
        let is_done = told.recv_timeout(AT_ONCE).is_ok();
        if !is_done {
            let still = || told.recv_timeout(Duration::from_millis(5)).is_err();
            pipes.iter().for_each(|pipe| wake_readers(pipe));
            while still() {
                pipes.iter().for_each(|pipe| wake_readers(pipe));
            }
        }
        is_done
    });
    let done = act();
    tell.send(()).unwrap();
    assert!(watching.join().unwrap(), "окно ждало диска");
    done
}

/// Тем, кто читает этот канал, отвечает концом файла.
fn wake_readers(pipe: &Path) {
    let no_wait = rustix::fs::OFlags::NONBLOCK.bits().cast_signed();
    let mut options = fs::File::options();
    std::os::unix::fs::OpenOptionsExt::custom_flags(options.write(true), no_wait);
    drop(options.open(pipe));
}

/// Записка о копии, которую диск не отдаёт: прочесть её не выйдет, пока не разбудят.
fn hung_note(copy: &Path) -> PathBuf {
    let name = copy.file_name().unwrap().to_str().unwrap();
    let note = copy.with_file_name(format!(".{name}.note"));
    let _ = fs::remove_file(&note);
    let made = std::process::Command::new("mkfifo").arg(&note).status();
    assert!(made.unwrap().success());
    note
}

/// Прошлый запуск оставил копию с одной меткой, а нынешний её открыл.
fn with_the_rescued_copy(own: &TempDir) -> (EditorApp, PathBuf) {
    let places = SafePlaces::within(own.path());
    let mut app = app_with_files(None, None, writer());
    app.keep_copies_in(places.clone());
    edit_document(&mut app, 1.0);
    assert_eq!(app.end_by_system(), crate::app::Farewell::Done);
    let copy = places.untold(&[]).remove(0);
    let mut next = app_with_files(None, None, writer());
    next.keep_copies_in(places);
    next.answer_copy_question(CopyAnswer::Open);
    next.wait_for_opening();
    assert_eq!(next.document().markers().len(), 1);
    (next, copy)
}

/// Автосохранение выключено. Метку поставили и отменили: терять нечего, но номер её дописывают в файл. Пока он пишется, вышла ещё одна
/// правка. Записывать её никто не просил: о ней спрашивают, а файл прежний.
#[test]
fn waiting_for_the_numbers_is_not_a_consent_to_save() {
    let directory = TempDir::new("numbers-consent");
    let path = directory.file("film.fcreator");
    let (started, writes) = mpsc::channel();
    let (proceed, permission) = mpsc::channel();
    let gated = GatedWriter {
        started,
        proceed: permission.into(),
    };
    let mut app = app_with_files(None, Some(path.clone()), Box::new(gated));
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    proceed.send(()).unwrap();
    wait_for_save(&mut app);
    writes.recv_timeout(AT_ONCE).unwrap();
    edit_document(&mut app, 2.0);
    app.controller.undo().unwrap();

    app.request_close();
    app.pump_until("счёт дописывают", |_| {
        writes.try_recv().is_ok()
    });
    edit_document(&mut app, 3.0);
    // Второе разрешение — на случай, если редактор всё-таки возьмётся за документ.
    proceed.send(()).unwrap();
    proceed.send(()).unwrap();
    wait_for_save(&mut app);

    assert_eq!(markers_in(&path), 1, "записали без спроса");
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    assert!(!app.save.take_close_approval());
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    wait_for_close(&Context::default(), &mut app, 1.0);
    assert_eq!(markers_in(&path), 1);
}

/// Автосохранение пишет перед новым проектом, а человек его тут же выключил и поправил ещё. Первую правку записать успели разрешить, вторую —
/// уже нет: о ней спрашивают.
#[test]
fn autosave_turned_off_while_it_writes_is_no_consent_to_the_rest() {
    let directory = TempDir::new("autosave-consent");
    let path = directory.file("film.fcreator");
    let (started, writes) = mpsc::channel();
    let (proceed, permission) = mpsc::channel();
    let gated = GatedWriter {
        started,
        proceed: permission.into(),
    };
    let mut app = app_with_files(None, Some(path.clone()), Box::new(gated));
    app.apply_file_choice(FileMenuChoice::Save);
    proceed.send(()).unwrap();
    wait_for_save(&mut app);
    writes.recv_timeout(AT_ONCE).unwrap();
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    assert!(app.save.autosave_enabled());
    edit_document(&mut app, 1.0);

    app.apply_file_choice(FileMenuChoice::New);
    writes.recv_timeout(AT_ONCE).unwrap();
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    edit_document(&mut app, 2.0);
    // Второй раз спрашивать диск не о чем, но если он понадобится, проверка увидит лишнюю метку, а не повиснет.
    (0..2).for_each(|_| proceed.send(()).unwrap());
    wait_for_save(&mut app);

    assert_eq!(markers_in(&path), 1, "записали без спроса");
    assert_eq!(app.save.question(), Some(PendingIntent::NewProject));
    assert_eq!(app.controller.stored_document().markers().len(), 2);
}

/// Диск завис: три попытки открыть тот же файл подряд, и от каждой можно отказаться сразу. Диск ожил, а прежние попытки так и висят, — четвёртая
/// открывает: брошенного чтения никто не ждёт.
#[test]
fn a_hung_file_can_be_left_and_asked_for_again() {
    let folder = TempDir::new("hung-again");
    let slow = SlowFile::at(folder.file("film.fcreator"), foreign(5));
    let mut app = app_with_files(None, None, writer());
    let mut held = Vec::new();
    for attempt in 0..3 {
        app.apply_file_choice(FileMenuChoice::OpenRecent(slow.path.clone()));
        held.push(slow.hold());
        (0..20).for_each(|_| app.pump_save());
        assert!(app.save.opening().is_some(), "попытка {attempt}");
        app.save.stop_opening(&mut app.save_events);
        assert!(app.save.opening().is_none(), "попытка {attempt}");
        app.pump_save();
        assert_eq!(app.document().markers().len(), 0);
    }
    slow.becomes_usual();
    app.apply_file_choice(FileMenuChoice::OpenRecent(slow.path.clone()));
    app.wait_for_opening();
    assert_eq!(app.document().markers().len(), 5);
    assert_eq!(app.save.location(), Some(&*slow.path));
    assert_eq!(app.controller.home().trouble(), None, "файл не заняли сами");
    // Проснулись и прежние: открытому проекту до них дела нет.
    drop(held);
    edit_document(&mut app, 60.0);
    save(&mut app);
    assert_eq!(markers_in(&slow.path), 6);
}

/// Проект читается, а записка рядом с ним — нет: диск завис на ней. Окно этого не замечает, и от открытия по-прежнему можно отказаться.
#[test]
fn a_note_the_disk_does_not_give_holds_nobody() {
    let folder = TempDir::new("hung-note");
    let path = folder.file("film.fcreator");
    fs::write(&path, foreign(2)).unwrap();
    let note = [hung_note(&path)];
    let mut app = app_with_files(None, None, writer());
    without_waiting(&note, || {
        app.apply_file_choice(FileMenuChoice::OpenRecent(path.clone()));
        for _ in 0..200 {
            app.pump_save();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(app.save.opening().is_some());
        app.save.stop_opening(&mut app.save_events);
    });
    assert_eq!(app.document().markers().len(), 0);
    wake_readers(&note[0]);
}

/// Со спасённой работой расстаются, а диск под прежней копией завис. Ни новый проект, ни закрытие окна его не ждут.
#[test]
fn a_hung_copy_does_not_hold_the_window_that_leaves_it() {
    for is_closing in [false, true] {
        let own = TempDir::new("hung-leaving");
        let (mut app, copy) = with_the_rescued_copy(&own);
        // Папка зависла: ни ответа человека не записать, ни копии не тронуть.
        let (let_go, hung) = mpsc::channel::<()>();
        let hung = Mutex::new(hung);
        let places = SafePlaces::within(own.path());
        let places = places.on_disk(
            || AT_ONCE,
            move |_, _| {
                let _ = hung.lock().unwrap().recv();
                Ok(())
            },
        );
        app.controller.home().keep_copies_in(places);
        without_waiting(&[], || {
            if is_closing {
                app.request_close();
            } else {
                app.apply_file_choice(FileMenuChoice::New);
            }
            app.apply_unsaved_answer(UnsavedAnswer::Discard);
            if is_closing {
                wait_for_close(&Context::default(), &mut app, 1.0);
            } else {
                app.pump_save();
                assert_eq!(app.document().markers().len(), 0);
            }
        });
        assert_eq!(markers_in(&copy), 1, "копия осталась человеку");
        drop(let_go);
    }
}

/// Файл изменили снаружи, и окно об этом спросило. Пока вопрос висел, программа записала проект в другой файл: отвечать больше не о чем, и
/// чужая работа цела, на что бы ни нажали.
#[test]
fn a_question_about_a_file_goes_when_the_project_moves() {
    let folder = TempDir::new("moved-away");
    let (path, other) = (folder.file("film.fcreator"), folder.file("other.fcreator"));
    let mut app = saved_and_edited(&path, writer());
    let theirs = foreign(5);
    fs::write(&path, &theirs).unwrap();
    save(&mut app);
    assert!(app.save.asks_now());
    neighbour_saves_as(&mut app, &other);
    app.pump_save();
    let is_asked = app.save.stuck().is_some();
    app.answer_file_question(FileChoice::Replace);
    wait_for_save(&mut app);
    assert_eq!(fs::read(&path).unwrap(), theirs, "чужую работу затёрли");
    assert!(!is_asked, "спрашивать больше не о чем");
    assert_eq!(app.save.location(), Some(&*other));
    assert_eq!(markers_in(&other), 2);
}

/// То же, а вопрос держал закрытие окна: проект записан, и окно закрывается, как и просили.
#[test]
fn what_waited_for_the_question_goes_on_when_the_project_moves() {
    let folder = TempDir::new("moved-closing");
    let (path, other) = (folder.file("film.fcreator"), folder.file("other.fcreator"));
    let mut app = saved_and_edited(&path, writer());
    fs::write(&path, foreign(5)).unwrap();
    app.request_close();
    app.apply_unsaved_answer(UnsavedAnswer::Save);
    wait_for_save(&mut app);
    assert!(app.save.asks_now());
    neighbour_saves_as(&mut app, &other);
    wait_for_close(&Context::default(), &mut app, 1.0);
    assert_eq!(markers_in(&other), 2);
}

/// «Open that version», а чужая версия испорчена. Человек узнаёт и об этом, и о том, где лежит копия его работы и что с ней станет.
#[test]
fn both_the_failure_and_the_kept_copy_are_told() {
    let (folder, own) = (TempDir::new("both-told"), TempDir::new("both-told-own"));
    let path = folder.file("film.fcreator");
    let mut app = saved_and_edited(&path, writer());
    let places = SafePlaces::within(own.path());
    app.keep_copies_in(places.clone());
    fs::write(&path, "not a project").unwrap();
    save(&mut app);
    app.answer_file_question(FileChoice::OpenTheirs);
    wait_for_save(&mut app);
    let copy = places.untold(&[]).remove(0);
    let notice = app.state.last_notice.clone().unwrap();
    let detail = app.state.notice_detail().unwrap_or_default().to_owned();
    assert!(notice.contains("Could not open"), "{notice}");
    assert!(notice.contains("copy"), "о копии ни слова: {notice}");
    assert!(notice.contains("until you save"), "{notice}");
    assert!(detail.contains(&copy.display().to_string()), "{detail}");
    assert_eq!(app.document().markers().len(), 2, "своё на месте");
    assert_eq!(markers_in(&copy), 2);
    // Сказанное сбывается: работа легла в файл — копии больше нет.
    neighbour_saves_as(&mut app, &folder.file("mine.fcreator"));
    app.controller.home().wait_until_tidy();
    assert!(!copy.exists());
}

/// Человек согласился открыть найденную копию, а под её именем уже лежит другой проект. Это не она: не открывают ничего и говорят почему.
#[test]
fn a_copy_that_was_swapped_is_not_opened() {
    let own = TempDir::new("swapped-copy");
    let places = SafePlaces::within(own.path());
    let mut app = app_with_files(None, None, writer());
    app.keep_copies_in(places.clone());
    edit_document(&mut app, 1.0);
    assert_eq!(app.end_by_system(), crate::app::Farewell::Done);
    let copy = places.untold(&[]).remove(0);
    let mut next = app_with_files(None, None, writer());
    next.keep_copies_in(places);
    another_marks(&mut next, 40.0);
    next.pump_save();
    let film = app.document().clone();
    save_document(
        &film,
        &own.file("other.fcreator"),
        &AtomicProjectWriter::new(),
    )
    .unwrap();
    fs::write(&copy, foreign(5)).unwrap();
    next.answer_copy_question(CopyAnswer::Open);
    next.apply_unsaved_answer(UnsavedAnswer::Discard);
    next.wait_for_opening();
    let open = next.controller.stored_document();
    assert_eq!(open.markers().len(), 1, "открыли подмену");
    let notice = next.state.last_notice.clone().unwrap();
    assert!(notice.contains("Could not open"), "{notice}");
    assert_eq!(markers_in(&copy), 5);
}
