//! Файл проекта, который трогаем не только мы: другая программа, второе окно, ссылка. Чужая работа цела, своя не пропадает, а
//! спрашивают один раз и только тогда, когда выбор за человеком.
use super::{
    close::{RepairableDisk, answer_button, saved_and_edited, wait_for_close},
    *,
};
use crate::{
    app::variant_panel_tests::neighbour_within, project_file::encode, saving::Autosaving,
    session::project::SafePlaces, ui::notices,
};
use kernel::{Link, Session};
use protocol::{Action, EventNumber, OperationId, Request, RequestId, ServerMessage};
use std::path::Path;

pub(super) fn writer() -> Box<AtomicProjectWriter> {
    Box::new(AtomicProjectWriter::new())
}

/// Чужая запись: проект с этим числом меток.
pub(super) fn foreign(markers: u32) -> Vec<u8> {
    let mut other = EditorApp::for_tests(AppConfig::default());
    for second in 1..=markers {
        edit_document(&mut other, f64::from(second) * 10.0);
    }
    encode(other.document()).unwrap()
}

pub(super) fn markers_in(path: &Path) -> usize {
    load_document(path).unwrap().document.markers().len()
}

pub(super) fn save(app: &mut EditorApp) {
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(app);
}

/// Последнее, что программа видела: без этого просьб о проекте от неё не принимают.
pub(super) fn last_event((session, link): (&Session, Link)) -> EventNumber {
    let answer = session.handle(link, RequestId(0), Request::Situation);
    let ServerMessage::Situation { situation, .. } = answer else {
        panic!("ответ не об обстановке: {answer:?}");
    };
    situation.event
}

/// Чужая программа записывает проект в другой файл, и дальше он живёт там. Папку этого файла ей разрешили.
pub(super) fn neighbour_saves_as(app: &mut EditorApp, path: &Path) {
    let folder = path.parent().expect("папка файла");
    let (session, link) = neighbour_within(app, &[folder]);
    let request = Request::Act(Action {
        operation: OperationId::new("save-elsewhere").unwrap(),
        seen: Some(last_event((&session, link))),
        action: "project.save_as".to_owned(),
        input: serde_json::json!({ "path": path }),
    });
    let answer = session.handle(link, RequestId(1), request);
    assert!(matches!(answer, ServerMessage::Done { .. }), "{answer:?}");
}

/// Срок автосохранения вышел, и писарь закончил.
pub(super) fn time_is_up(app: &mut EditorApp) {
    app.save_flow().time_is_up();
    wait_for_save(app);
}

pub(super) fn asks(context: &Context, app: &mut EditorApp, title: &str) -> bool {
    // Окно вопроса первый кадр только измеряет себя.
    let _ = run_frame(context, app, Vec::new(), 1.0);
    let texts = run_frame(context, app, Vec::new(), 1.1);
    texts.iter().any(|text| text == title)
}

/// Второе окно той же программы: свой документ, свой владелец файла.
pub(super) fn second_window(path: &Path) -> EditorApp {
    let mut app = app_with_files(Some(path.to_owned()), None, writer());
    app.apply_file_choice(FileMenuChoice::Open);
    app.wait_for_opening();
    app
}

/// Файл изменили снаружи. Ctrl+S его не затирает, а спрашивает, и каждый ответ делает ровно то, что обещает.
#[test]
fn a_file_changed_outside_is_asked_about_and_every_answer_is_kept() {
    let answers = [
        None,
        Some("Replace it"),
        Some("Open that version"),
        Some("Save as…"),
    ];
    for answer in answers {
        let folder = TempDir::new("changed-outside");
        let (path, other) = (folder.file("film.fcreator"), folder.file("mine.fcreator"));
        let mut app = saved_and_edited(&path, writer());
        let copies = SafePlaces::within(folder.path());
        app.keep_copies_in(copies.clone());
        app.save.use_picker(Box::new(ScriptedPicker {
            open: None,
            save: Some(other.clone()),
            save_calls: AtomicUsize::new(0),
            media: Vec::new(),
        }));
        let theirs = foreign(5);
        fs::write(&path, &theirs).unwrap();
        save(&mut app);
        assert_eq!(fs::read(&path).unwrap(), theirs, "чужое цело");
        assert_eq!(app.document().markers().len(), 2, "своё в памяти");
        let context = Context::default();
        assert!(asks(&context, &mut app, notices::CHANGED_OUTSIDE_TITLE));
        let Some(answer) = answer else {
            // Escape: решить потом. Ничего не изменилось, и следующий Ctrl+S спросит снова.
            app.answer_file_question(FileChoice::Later);
            assert!(!asks(&context, &mut app, notices::CHANGED_OUTSIDE_TITLE));
            assert_eq!(app.controller.save_state(), SaveState::SaveFailed);
            save(&mut app);
            assert!(asks(&context, &mut app, notices::CHANGED_OUTSIDE_TITLE));
            assert_eq!(fs::read(&path).unwrap(), theirs);
            continue;
        };
        answer_button(&context, &mut app, answer, 2.0);
        wait_for_save(&mut app);
        assert_eq!(app.controller.save_state(), SaveState::Saved, "{answer}");
        let (own, in_file) = (app.document().markers().len(), markers_in(&path));
        match answer {
            "Replace it" => assert_eq!((own, in_file), (2, 2)),
            "Open that version" => {
                assert_eq!((own, in_file), (5, 5));
                let kept = copies.untold(&[]);
                assert_eq!(markers_in(&kept[0]), 2, "своя версия лежит копией");
                // Говорят об этом, только сверив её ещё раз.
                app.controller.home().wait_until_tidy();
                app.pump_save();
                let notice = app.state.last_notice.as_deref();
                assert_eq!(notice, Some("Your version is kept as a copy."));
                assert_eq!(app.state.notice_detail(), kept[0].to_str());
            }
            _ => {
                assert_eq!((own, in_file), (2, 5));
                assert_eq!(markers_in(&other), 2);
                assert_eq!(app.save_flow().location(), Some(&*other));
            }
        }
        // Дальше проект живёт обычной жизнью.
        edit_document(&mut app, 7.0);
        save(&mut app);
        assert_eq!(app.controller.save_state(), SaveState::Saved);
    }
}

/// Пока человек решал, чужая программа записала файл ещё раз. Согласие было на прежнее, и о новом спросят снова.
#[test]
fn consent_to_replace_does_not_cover_what_came_later() {
    let folder = TempDir::new("changed-twice");
    let path = folder.file("film.fcreator");
    let mut app = saved_and_edited(&path, writer());
    fs::write(&path, foreign(5)).unwrap();
    save(&mut app);
    let later = foreign(6);
    fs::write(&path, &later).unwrap();
    app.answer_file_question(FileChoice::Replace);
    wait_for_save(&mut app);
    assert_eq!(fs::read(&path).unwrap(), later);
    let context = Context::default();
    assert!(asks(&context, &mut app, notices::CHANGED_OUTSIDE_TITLE));
}

/// Первая запись нового проекта сорвалась: диск полон. Пока его освобождали, под выбранным именем появился чужой проект. Повтор его
/// не затирает, сколько бы раз ни пробовал, а человека о месте спросят снова.
#[test]
fn a_repeated_first_save_does_not_replace_what_appeared_meanwhile() {
    let folder = TempDir::new("first-save-again");
    let path = folder.file("film.fcreator");
    let is_well = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let disk = RepairableDisk(is_well.clone());
    let mut app = app_with_files(None, Some(path.clone()), Box::new(disk));
    edit_document(&mut app, 1.0);
    save(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::SaveFailed);
    let theirs = foreign(5);
    fs::write(&path, &theirs).unwrap();
    is_well.store(true, Ordering::Relaxed);
    time_is_up(&mut app);
    assert!(fs::read(&path).unwrap() == theirs, "срок автосохранения");
    save(&mut app);
    assert_eq!(app.document().markers().len(), 1);
    assert_ne!(app.controller.save_state(), SaveState::NeverSaved);
}

/// То же, но место так и осталось свободным: повтор доводит дело до конца без вопросов.
#[test]
fn a_repeated_first_save_takes_the_free_place() {
    let folder = TempDir::new("first-save-free");
    let path = folder.file("film.fcreator");
    let is_well = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let disk = RepairableDisk(is_well.clone());
    let mut app = app_with_files(None, Some(path.clone()), Box::new(disk));
    edit_document(&mut app, 1.0);
    save(&mut app);
    is_well.store(true, Ordering::Relaxed);
    time_is_up(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    assert_eq!(markers_in(&path), 1);
}

/// Вопрос на экране, а файл меняют ещё раз, и автосохранение успевает на него взглянуть. Отвечает человек на то, что видел: новую
/// версию его «Replace it» не затирает, о ней спрашивают снова.
#[test]
fn autosave_does_not_move_the_consent_to_a_newer_version() {
    let folder = TempDir::new("consent-moved");
    let path = folder.file("film.fcreator");
    let mut app = saved_and_edited(&path, writer());
    fs::write(&path, foreign(5)).unwrap();
    save(&mut app);
    let context = Context::default();
    assert!(asks(&context, &mut app, notices::CHANGED_OUTSIDE_TITLE));
    let later = foreign(6);
    fs::write(&path, &later).unwrap();
    time_is_up(&mut app);
    // Щелчок по надписи в шапке мог прийти мгновением раньше вопроса: ответ на него тоже согласия не двигает.
    app.save_flow().ask_about_file();
    wait_for_save(&mut app);
    app.answer_file_question(FileChoice::Replace);
    wait_for_save(&mut app);
    assert_eq!(fs::read(&path).unwrap(), later);
    assert!(asks(
        &Context::default(),
        &mut app,
        notices::CHANGED_OUTSIDE_TITLE
    ));
    app.answer_file_question(FileChoice::Replace);
    wait_for_save(&mut app);
    assert_eq!(markers_in(&path), 2, "а на неё согласились отдельно");
}

/// На чужую запись наткнулось автосохранение. Человек тянет клип и ни о чём не просил: вопрос ждёт, пока он отпустит мышь, и
/// задают его один раз, сколько бы сроков ни вышло.
#[test]
fn autosave_asks_once_and_not_in_the_middle_of_a_move() {
    let folder = TempDir::new("autosave-changed-outside");
    let path = folder.file("film.fcreator");
    let mut app = saved_and_edited(&path, writer());
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    let (ours, theirs) = (fs::read(&path).unwrap(), foreign(5));
    fs::write(&path, &theirs).unwrap();
    app.apply_actions(vec![EditorAction::BeginGesture]);
    time_is_up(&mut app);
    let shown = |app: &EditorApp| app.save_flow().asks_now();
    let hand = egui::Event::PointerButton {
        pos: egui::Pos2::new(2.0, 2.0),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    let context = Context::default();
    let _ = run_frame(&context, &mut app, vec![hand], 0.5);
    let _ = run_frame(&context, &mut app, Vec::new(), 0.6);
    assert!(app.controller.gesture_active() && !shown(&app));
    app.apply_actions(vec![EditorAction::CommitGesture]);
    assert!(asks(
        &Context::default(),
        &mut app,
        notices::CHANGED_OUTSIDE_TITLE
    ));
    app.answer_file_question(FileChoice::Later);
    for _ in 0..3 {
        time_is_up(&mut app);
        assert!(!asks(
            &Context::default(),
            &mut app,
            notices::CHANGED_OUTSIDE_TITLE
        ));
    }
    assert_eq!(fs::read(&path).unwrap(), theirs);
    // Файл вернули как был: беда прошла, и работа ложится в него сама.
    fs::write(&path, ours).unwrap();
    time_is_up(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    assert_eq!(markers_in(&path), 2);
}

/// Окно закрывают, автосохранение включено, а файл изменила другая программа. Молча не теряется ничего: спрашивают о файле, а
/// после ответа окно закрывается, как и просили.
#[test]
fn closing_over_a_foreign_change_asks_first() {
    let folder = TempDir::new("close-changed-outside");
    let path = folder.file("film.fcreator");
    let mut app = saved_and_edited(&path, writer());
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    let theirs = foreign(5);
    fs::write(&path, &theirs).unwrap();
    app.request_close();
    wait_for_save(&mut app);
    assert!(!app.save.take_close_approval());
    assert_eq!(fs::read(&path).unwrap(), theirs);
    let context = Context::default();
    assert!(asks(&context, &mut app, notices::CHANGED_OUTSIDE_TITLE));
    // Передумал: окно остаётся. Просит снова — теперь ясно, что само не запишется, и вопрос обычный.
    app.answer_file_question(FileChoice::Later);
    assert!(app.save.question().is_none());
    app.request_close();
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    app.apply_unsaved_answer(UnsavedAnswer::Save);
    wait_for_save(&mut app);
    assert!(asks(&context, &mut app, notices::CHANGED_OUTSIDE_TITLE));
    app.answer_file_question(FileChoice::Replace);
    wait_for_close(&context, &mut app, 2.0);
    assert_eq!(markers_in(&path), 2);
}

/// Проект открыт во втором окне. Там его видно и можно править, но в файл пишет только первое. Закрылось первое, ничего не
/// изменив, — пишет второе.
#[test]
fn the_second_window_does_not_write_until_the_first_is_closed() {
    let folder = TempDir::new("two-windows");
    let path = folder.file("film.fcreator");
    let mut first = app_with_files(None, Some(path.clone()), writer());
    edit_document(&mut first, 1.0);
    save(&mut first);
    let mut second = second_window(&path);
    let notice = second.state.last_notice.clone().unwrap();
    assert!(notice.contains(notices::OPEN_ELSEWHERE_TITLE), "{notice}");
    assert_eq!(second.document().markers().len(), 1);
    second.apply_file_choice(FileMenuChoice::ToggleAutosave);
    edit_document(&mut second, 3.0);
    edit_document(&mut second, 4.0);
    let context = Context::default();
    time_is_up(&mut second);
    assert!(asks(&context, &mut second, notices::OPEN_ELSEWHERE_TITLE));
    second.answer_file_question(FileChoice::Later);
    save(&mut second);
    assert!(asks(&context, &mut second, notices::OPEN_ELSEWHERE_TITLE));
    second.answer_file_question(FileChoice::Later);
    assert_eq!(markers_in(&path), 1);

    // В этот же файл не запишет и третий проект, сколько бы раз человек ни согласился его заменить.
    let mut third = app_with_files(None, Some(path.clone()), writer());
    edit_document(&mut third, 1.0);
    save(&mut third);
    assert!(asks(&context, &mut third, notices::OPEN_ELSEWHERE_TITLE));
    assert_eq!(third.save_flow().location(), None);
    assert_eq!(markers_in(&path), 1);

    close_without_saving(&mut first);
    time_is_up(&mut second);
    assert_eq!(second.controller.save_state(), SaveState::Saved);
    assert_eq!(markers_in(&path), 3);
}

pub(super) fn close_without_saving(app: &mut EditorApp) {
    app.request_close();
    if app.save.question().is_some() {
        app.apply_unsaved_answer(UnsavedAnswer::Discard);
    }
    wait_for_close(&Context::default(), app, 5.0);
}

/// Первое окно перед закрытием сохранило своё. Второе его работы не затирает: файл с тех пор другой.
#[test]
fn the_second_window_does_not_undo_what_the_first_saved() {
    let folder = TempDir::new("two-windows-changed");
    let path = folder.file("film.fcreator");
    let mut first = saved_and_edited(&path, writer());
    let mut second = second_window(&path);
    second.apply_file_choice(FileMenuChoice::ToggleAutosave);
    edit_document(&mut second, 3.0);
    edit_document(&mut second, 4.0);
    save(&mut first);
    close_without_saving(&mut first);
    let theirs = fs::read(&path).unwrap();
    time_is_up(&mut second);
    assert_eq!(fs::read(&path).unwrap(), theirs);
    let context = Context::default();
    assert!(asks(&context, &mut second, notices::CHANGED_OUTSIDE_TITLE));
}

/// Имя набрали без расширения, а проект с таким именем уже есть. Диалог о нём не спрашивал — значит, и заменять его нельзя.
#[test]
fn a_name_completed_by_the_editor_never_replaces_a_file() {
    let folder = TempDir::new("completed-name");
    let taken = folder.file("film.fcreator");
    fs::write(&taken, "someone's work").unwrap();
    let mut app = app_with_files(None, Some(folder.file("film")), writer());
    edit_document(&mut app, 1.0);
    save(&mut app);
    assert_eq!(fs::read(&taken).unwrap(), b"someone's work");
    let notice = app.state.last_notice.clone().unwrap();
    assert!(notice.contains("already exists"), "{notice}");
    assert_eq!(app.save_flow().location(), None, "место спросят снова");
    assert_eq!(app.document().markers().len(), 1);
}

/// Человек выбрал место для проекта, когда в прежний файл как раз писало автосохранение. Второй раз выбирать не просят.
#[test]
fn a_place_chosen_during_a_write_is_not_asked_for_again() {
    let folder = TempDir::new("save-as-late");
    let (path, other) = (folder.file("film.fcreator"), folder.file("other.fcreator"));
    let (started, writes) = std::sync::mpsc::channel();
    let (proceed, permission) = std::sync::mpsc::channel();
    let gated = super::close::GatedWriter {
        started,
        proceed: permission.into(),
    };
    proceed.send(()).unwrap();
    let mut app = saved_and_edited(&path, Box::new(gated));
    app.save.use_picker(Box::new(ScriptedPicker {
        open: None,
        save: Some(other.clone()),
        save_calls: AtomicUsize::new(0),
        media: Vec::new(),
    }));
    writes.recv_timeout(Duration::from_secs(2)).unwrap();
    app.save_flow().save_itself(Autosaving {
        is_on: true,
        every: Duration::from_secs(600),
    });
    app.save_flow().time_is_up();
    writes.recv_timeout(Duration::from_secs(2)).unwrap();
    // Окно о записи ещё не слышало: просьба доходит до выбора места.
    app.apply_file_choice(FileMenuChoice::SaveAs);
    proceed.send(()).unwrap();
    proceed.send(()).unwrap();
    wait_for_save(&mut app);
    assert_eq!(app.save_flow().location(), Some(&*other));
    assert_eq!(markers_in(&other), 2);
}
