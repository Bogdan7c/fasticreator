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
    desktop::FolderAnswer,
    session::project::{Lifetime, SafePlaces},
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
pub(super) struct Suggested {
    pub(super) offered: Arc<Mutex<Vec<PathBuf>>>,
    pub(super) answer: Option<PathBuf>,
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
pub(super) fn homeless(folder: &TempDir) -> EditorApp {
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

/// Чужую версию открывают, только когда своя уже лежит копией, и не до перезагрузки. Такой копии не вышло — всё остаётся как было, и
/// сказано почему.
#[test]
fn their_version_is_not_opened_until_ours_is_kept() {
    let (folder, own) = (TempDir::new("take-theirs"), TempDir::new("take-theirs-own"));
    let memory = TempDir::new("take-theirs-memory");
    let path = folder.file("film.fcreator");
    let mut app = saved_and_edited(&path, writer());
    app.keep_copies_in(places_of(&own, &memory));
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
    next.wait_for_opening();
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
    next.controller.home().wait_until_tidy();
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
        next.wait_for_opening();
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

/// Спасённую работу сохраняют, а диск медленный. Пока запись идёт, вышла ещё одна правка, и просьба системы успела положить её в
/// копию. Запоздавшая запись о ней не знает, и копия остаётся: новее неё нет ничего.
#[test]
fn a_late_save_does_not_remove_a_newer_copy() {
    let (folder, own) = (TempDir::new("late-save"), TempDir::new("late-save-own"));
    let places = SafePlaces::within(own.path());
    let mut app = app_with_files(None, None, writer());
    app.keep_copies_in(places.clone());
    edit_document(&mut app, 1.0);
    assert_eq!(app.end_by_system(), Farewell::Done);
    let mut next = app_with_files(None, None, writer());
    next.keep_copies_in(places.clone());
    next.answer_copy_question(CopyAnswer::Open);
    next.wait_for_opening();
    let (host, home) = (
        next.controller.host().clone(),
        next.controller.home().clone(),
    );
    let film = folder.file("film.fcreator");
    let to = crate::session::project::Destination::free(&film);
    let cause = kernel::Cause::kernel();
    let slow = home
        .begin_save(&host, to, host.project_turn(), None, cause)
        .ok()
        .unwrap();
    edit_document(&mut next, 2.0);
    let mut last = crate::ending::LastSave::new(
        host.clone(),
        home.clone(),
        crate::ending::AtTheEnd::AskAutosaving,
    );
    let mut keep = || last.keep(Duration::from_millis(50), &|| false).unwrap();
    let crate::ending::Kept::Aside { copy, .. } = keep() else {
        panic!("своего файла ещё нет");
    };
    assert_eq!(markers_in(&copy), 2);
    slow.carry_out(&host, &AtomicProjectWriter::new()).unwrap();
    assert_eq!(markers_in(&film), 1, "дошла старая версия");
    assert_eq!(markers_in(&copy), 2, "а новая лежит только здесь");
    // Копию убрали мимо нас: помнить о ней мало, её пишут заново.
    fs::remove_file(&copy).unwrap();
    let crate::ending::Kept::Aside { copy, .. } = keep() else {
        panic!("правка в свой файл ещё не легла");
    };
    assert_eq!(markers_in(&copy), 2);
    // Легла и она — и от копии ничего не остаётся.
    let own_file = crate::session::project::Destination::OwnFile;
    crate::session::project::write(
        &host,
        &home,
        own_file,
        host.project_turn(),
        kernel::Cause::kernel(),
    )
    .unwrap();
    home.wait_until_tidy();
    assert_eq!(markers_in(&film), 2);
    assert!(places.untold(&[]).is_empty() && !copy.exists());
}

/// Копию унесли проводником, и под прежним именем теперь другой проект. Он обычный: о нём не спрашивают, открывается он со своим файлом, и под другим именем его сохраняют, не
/// трогая прежнего.
#[test]
fn an_ordinary_project_is_never_taken_for_a_copy() {
    {
        let own = TempDir::new("stale-note");
        let places = SafePlaces::within(own.path());
        let mut app = app_with_files(None, None, writer());
        app.keep_copies_in(places.clone());
        edit_document(&mut app, 1.0);
        assert_eq!(app.end_by_system(), Farewell::Done);
        let copy = places.untold(&[]).remove(0);
        fs::rename(&copy, own.file("taken away.fcreator")).unwrap();
        fs::write(&copy, foreign(5)).unwrap();
        assert!(places.untold(&[]).is_empty());
        let elsewhere = own.file("elsewhere.fcreator");
        let mut next = app_with_files(Some(copy.clone()), Some(elsewhere.clone()), writer());
        next.apply_file_choice(FileMenuChoice::Open);
        next.wait_for_opening();
        assert_eq!(next.controller.save_state(), SaveState::Saved);
        assert_eq!(next.save.location(), Some(&*copy));
        next.apply_file_choice(FileMenuChoice::SaveAs);
        wait_for_save(&mut next);
        assert_eq!(markers_in(&elsewhere), 5);
        assert_eq!(markers_in(&copy), 5, "прежний файл на месте");
    }
}

/// Копия поместилась только туда, что исчезнет при перезагрузке. Это ещё не сохранено: окно остаётся и говорит, где она лежит.
#[test]
fn a_copy_that_a_restart_erases_is_not_enough() {
    let (own, shared) = (TempDir::new("restart-own"), TempDir::new("until-restart"));
    let mut app = app_with_files(None, None, writer());
    app.keep_copies_in(places_of(&own, &shared));
    edit_document(&mut app, 1.0);
    close_folder(&own);
    assert_eq!(app.end_by_system(), Farewell::PersonDecides);
    let copies = SafePlaces::untold(&places_of(&own, &shared), &[]);
    assert_eq!(markers_in(&copies[0]), 1, "но и она лучше, чем ничего");
    let context = Context::default();
    assert!(asks(&context, &mut app, notices::ONLY_FOR_NOW_TITLE));
    let texts = run_frame(&context, &mut app, Vec::new(), 1.2);
    let folder = copies[0].display().to_string();
    assert!(texts.iter().any(|text| text.contains(&folder)), "{texts:?}");
    // Место нашлось: копию кладут туда, а временная больше не нужна.
    fs::set_permissions(own.path(), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(app.end_by_system(), Farewell::Done);
    assert!(!copies[0].exists());
    let kept = SafePlaces::within(own.path()).untold(&[]);
    assert_eq!(markers_in(&kept[0]), 1);
}

/// Человек остался с работой, у которой есть лишь временная копия, и сохранил её сам. Копии больше нет, и в следующий раз не скажут ни о
/// ней, ни о пропаже.
#[test]
fn a_temporary_copy_goes_when_the_work_is_saved() {
    let (own, shared) = (TempDir::new("stay-own"), TempDir::new("stay-shared"));
    let places = places_of(&own, &shared);
    let film = shared.file("film.fcreator");
    let mut app = app_with_files(None, Some(film.clone()), writer());
    app.keep_copies_in(places.clone());
    edit_document(&mut app, 1.0);
    close_folder(&own);
    assert_eq!(app.end_by_system(), Farewell::PersonDecides);
    assert_eq!(places.untold(&[]).len(), 1);
    app.answer_homeless(HomelessAnswer::Stay);
    edit_document(&mut app, 2.0);
    save(&mut app);
    app.controller.home().wait_until_tidy();
    assert_eq!(markers_in(&film), 2);
    assert!(places.untold(&[]).is_empty());
    assert!(places.lost().is_empty());
}

/// Отложенный вопрос о копии: сама она остаётся, и следующий запуск спросит снова.
#[test]
fn a_copy_can_wait_for_the_next_time() {
    let own = TempDir::new("copy-later");
    let places = SafePlaces::within(own.path());
    let mut app = app_with_files(None, None, writer());
    app.keep_copies_in(places.clone());
    edit_document(&mut app, 1.0);
    assert_eq!(app.end_by_system(), Farewell::Done);
    for _ in 0..2 {
        let mut next = app_with_files(None, None, writer());
        next.keep_copies_in(places.clone());
        let context = Context::default();
        assert!(asks(&context, &mut next, notices::KEPT_COPY_TITLE));
        answer_button(&context, &mut next, "Later", 2.0);
        let context = Context::default();
        assert!(!asks(&context, &mut next, notices::KEPT_COPY_TITLE));
        assert!(next.document().markers().is_empty());
    }
    assert_eq!(markers_in(&places.untold(&[])[0]), 1);
}

/// «Open that version», а личная папка зависла. Закрыть окно это не мешает.
#[test]
fn a_hung_folder_does_not_hold_the_window() {
    let (folder, own) = (TempDir::new("hung-theirs"), TempDir::new("hung-theirs-own"));
    let path = folder.file("film.fcreator");
    let mut app = saved_and_edited(&path, writer());
    app.keep_copies_in(SafePlaces::within(own.path()));
    let copies = own.file("Unsaved projects");
    fs::create_dir(&copies).unwrap();
    // Канал, который можно только читать: открыть его нельзя, пока никто в него не пишет, и попытка висит.
    let lock = copies.join(".film.fcreator.lock");
    let made = std::process::Command::new("mkfifo")
        .args(["-m", "444"])
        .arg(&lock)
        .status();
    assert!(made.unwrap().success());
    fs::write(&path, foreign(5)).unwrap();
    save(&mut app);
    app.answer_file_question(FileChoice::OpenTheirs);
    let (closed, is_closed) = std::sync::mpsc::channel::<()>();
    let rescue = std::thread::spawn(move || {
        // Не закрылось — отпускаем сами, иначе проверка висела бы вечно.
        let waited = is_closed.recv_timeout(Duration::from_secs(20));
        fs::set_permissions(&lock, fs::Permissions::from_mode(0o666)).unwrap();
        let both = fs::File::options().read(true).write(true).open(&lock);
        std::thread::sleep(Duration::from_millis(200));
        drop(both.unwrap());
        assert!(waited.is_ok(), "окно ждало зависшую папку");
    });
    drop(app);
    let _ = closed.send(());
    rescue.join().unwrap();
}

/// Копии лежат в разных папках, а показали одну. Говорят только о том, что в ней, и только если проводник открылся.
#[test]
fn only_what_was_shown_is_told() {
    let (own, project) = (TempDir::new("shown-own"), TempDir::new("shown-project"));
    let film = project.file("Trip.fcreator");
    let places = SafePlaces::within(own.path());
    let mut app = saved_and_edited(&film, writer());
    app.keep_copies_in(places.clone());
    assert_eq!(app.end_by_system(), Farewell::Done);
    let first = places.untold(&[]).remove(0);
    fs::File::open(&first)
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH)
        .unwrap();
    close_folder(&own);
    fs::set_permissions(
        own.file("Unsaved projects"),
        fs::Permissions::from_mode(0o500),
    )
    .unwrap();
    let mut app = app_with_files(Some(film.clone()), None, writer());
    app.apply_file_choice(FileMenuChoice::Open);
    app.wait_for_opening();
    edit_document(&mut app, 7.0);
    app.keep_copies_in(places.clone());
    assert_eq!(app.end_by_system(), Farewell::Done);
    fs::set_permissions(
        own.file("Unsaved projects"),
        fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    let recent = [film.clone()];
    assert_eq!(places.untold(&recent).len(), 2);
    for is_opened in [false, true] {
        let mut next = app_with_files(Some(film.clone()), None, writer());
        next.apply_file_choice(FileMenuChoice::Open);
        next.wait_for_opening();
        next.keep_copies_in(places.clone());
        // Просьбу приняли, а проводника на самом деле нет: об этом узнают только потом.
        next.folder_opener = match is_opened {
            true => |_, on_answer| {
                on_answer(FolderAnswer::Shown);
                Ok(())
            },
            false => |_, on_answer| {
                // Запустился и кончил ошибкой.
                use std::os::unix::process::ExitStatusExt as _;
                let status = std::process::ExitStatus::from_raw(3 << 8);
                on_answer(FolderAnswer::Refused(status));
                Ok(())
            },
        };
        next.answer_copy_question(CopyAnswer::ShowInFolder);
        let left = places.untold(&recent);
        if is_opened {
            assert_eq!(
                left,
                std::slice::from_ref(&first),
                "о ней спросят в другой раз"
            );
        } else {
            assert_eq!(left.len(), 2);
        }
    }
}

/// Пока вопрос висел, предложенную копию убрали. «Open» так и говорит, своё остаётся на месте, а об остальных спрашивают снова.
#[test]
fn a_copy_removed_while_it_is_offered_is_told_to_be_gone() {
    let (folder, own) = (TempDir::new("gone-copy"), TempDir::new("gone-copy-own"));
    let places = SafePlaces::within(own.path());
    for name in ["One", "Two"] {
        let mut app = saved_and_edited(&folder.file(&format!("{name}.fcreator")), writer());
        app.keep_copies_in(places.clone());
        app.left_over = Default::default();
        assert_eq!(app.end_by_system(), Farewell::Done);
    }
    let offered = places.untold(&[]);
    assert_eq!(offered.len(), 2);
    let mut next = app_with_files(None, None, writer());
    next.keep_copies_in(places.clone());
    fs::remove_file(&offered[0]).unwrap();
    next.answer_copy_question(CopyAnswer::Open);
    next.wait_for_opening();
    let notice = next.state.last_notice.clone().unwrap();
    assert!(
        notice.ends_with("this copy was removed while you were being asked"),
        "{notice}"
    );
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while next.left_over.is_searching() {
        assert!(std::time::Instant::now() < until, "снова не нашли");
        next.follow_left_over();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(next.left_over.offered().unwrap(), offered[1..]);
    // Открылась — и об этой до следующего запуска молчат.
    next.answer_copy_question(CopyAnswer::Open);
    next.wait_for_opening();
    assert!(
        next.state
            .last_notice
            .unwrap()
            .contains("It has no file of its own")
    );
    assert_eq!(next.left_over.offered().unwrap(), [] as [PathBuf; 0]);
}

fn places_of(own: &TempDir, shared: &TempDir) -> SafePlaces {
    let places = SafePlaces::of(Some(own.path().to_owned()), [shared.path().to_owned()]);
    places.that_live(Lifetime::UntilRestart)
}
