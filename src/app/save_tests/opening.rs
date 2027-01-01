//! Проект читает свой поток: пока диск думает, окно живёт, человек видит, чего ждёт, и может передумать. Открыт всё это время прежний проект, и
//! ни одна его правка не пропадает.
use super::{
    asked::another_marks,
    close::saved_and_edited,
    foreign::{asks, foreign, markers_in, save},
    *,
};
use crate::{
    session::project::{Next, SafePlaces, coming, slow_file::SlowFile},
    ui::notices,
};
use egui::{Event, Key, Modifiers};
use std::path::Path;

fn writer() -> Box<AtomicProjectWriter> {
    Box::new(AtomicProjectWriter::new())
}

/// Окно с записанным проектом, в котором одна метка есть в файле, а вторая ещё нет. Открыть просят `next`.
fn about_to_open(folder: &TempDir, next: &Path) -> (EditorApp, PathBuf) {
    let own = folder.file("own.fcreator");
    let mut app = saved_and_edited(&own, writer());
    app.save.use_picker(Box::new(ScriptedPicker {
        open: Some(next.to_owned()),
        save: None,
        save_calls: AtomicUsize::new(0),
        media: Vec::new(),
    }));
    (app, own)
}

fn theirs(folder: &TempDir) -> SlowFile {
    SlowFile::at(folder.file("theirs.fcreator"), foreign(5))
}

fn is_opening(app: &EditorApp, path: &Path) -> bool {
    let opening = app.save.opening();
    opening.is_some_and(|opening| opening.path == path)
}

/// Срок, после которого об открытии говорят, вышел.
fn wait_until_it_is_told(app: &EditorApp) {
    std::thread::sleep(app.config.layout.works.appears_after);
}

#[test]
fn a_slow_disk_does_not_hold_the_window() {
    let folder = TempDir::new("opening-slow");
    let film = theirs(&folder);
    let (mut app, own) = about_to_open(&folder, &film.path);
    save(&mut app);
    let context = Context::default();
    app.apply_file_choice(FileMenuChoice::Open);
    film.while_it_is_read(|| {
        // Мгновение ждут молча: иначе окно мигало бы вопросом при каждом открытии.
        let title = notices::opening_title("theirs.fcreator");
        app.config.layout.works.appears_after = Duration::from_secs(3600);
        assert!(!asks(&context, &mut app, &title));
        assert!(app.modal_blocks_editor_input(), "править пока нечего");
        app.config.layout.works.appears_after = Duration::ZERO;
        assert!(asks(&context, &mut app, &title));
        assert!(is_opening(&app, &film.path));
        assert_eq!(app.save.location(), Some(&*own), "открыт прежний");
        assert_eq!(app.document().markers().len(), 2);
    });
    app.wait_for_opening();
    assert_eq!(app.save.location(), Some(&*film.path));
    assert_eq!(app.document().markers().len(), 5);
    assert!(!app.modal_blocks_editor_input());
}

/// Передумал — и прочитанное потом никуда не встаёт, а согласие потерять правки кончилось вместе с открытием.
#[test]
fn a_person_who_changed_their_mind_keeps_the_project_and_its_work() {
    let folder = TempDir::new("opening-changed-mind");
    let film = theirs(&folder);
    let (mut app, own) = about_to_open(&folder, &film.path);
    let context = Context::default();
    app.apply_file_choice(FileMenuChoice::Open);
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    film.while_it_is_read(|| {
        wait_until_it_is_told(&app);
        let _ = run_frame(&context, &mut app, Vec::new(), 1.0);
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let _ = run_frame(&context, &mut app, vec![escape], 1.1);
        assert!(app.save.opening().is_none(), "ждать перестали сразу");
    });
    wait_until_it_is_told(&app);
    let _ = run_frame(&context, &mut app, Vec::new(), 2.0);
    assert_eq!(app.save.location(), Some(&*own));
    assert_eq!(app.document().markers().len(), 2, "правка на месте");
    app.apply_file_choice(FileMenuChoice::New);
    assert_eq!(app.save.question(), Some(PendingIntent::NewProject));
    // Это первый вопрос, а не повторный: чужие программы, пока он висит, работают.
    another_marks(&mut app, 4.0);
    app.controller.look();
    assert_eq!(app.controller.stored_document().markers().len(), 3);
}

/// Брошенное чтение держит файл, пока не кончится. Открыли его снова, не дожидаясь, — он свой, а не «открыт в другом окне», и остаётся своим, когда
/// кончится и брошенное.
#[test]
fn the_same_file_is_opened_again_as_ones_own() {
    let folder = TempDir::new("opening-again");
    let film = theirs(&folder);
    let (mut app, _) = about_to_open(&folder, &film.path);
    save(&mut app);
    app.apply_file_choice(FileMenuChoice::Open);
    let abandoned = film.hold();
    app.save.stop_opening(&mut app.save_events);
    film.becomes_usual();
    app.apply_file_choice(FileMenuChoice::Open);
    assert!(is_opening(&app, &film.path));
    app.wait_for_opening();
    assert_eq!(app.save.location(), Some(&*film.path));
    drop(abandoned);
    app.controller.home().wait_until_tidy();
    assert_eq!(app.controller.home().trouble(), None);
    edit_document(&mut app, 90.0);
    save(&mut app);
    assert_eq!(markers_in(&film.path), 6, "и пишут в него как в свой");
}

/// Правка, вышедшая, пока файл читали, в согласие не входила: проект не сменится, пока о ней не спросят.
#[test]
fn work_done_while_the_file_is_read_is_asked_about() {
    let folder = TempDir::new("opening-late-edit");
    let film = theirs(&folder);
    let (mut app, own) = about_to_open(&folder, &film.path);
    app.apply_file_choice(FileMenuChoice::Open);
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    film.while_it_is_read(|| edit_document(&mut app, 3.0));
    app.wait_for_opening();
    assert_eq!(app.save.location(), Some(&*own));
    assert_eq!(app.document().markers().len(), 3);
    assert_eq!(app.save.question(), Some(PendingIntent::OpenProject));
    // Ответили и о ней — открывают тот же файл, не спрашивая его второй раз.
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    app.wait_for_opening();
    assert_eq!(app.document().markers().len(), 5);
}

/// Окно закрывают, не дожидаясь диска, и несохранённое при этом берегут как обычно.
#[test]
fn a_window_is_closed_without_waiting_for_the_disk() {
    let folder = TempDir::new("opening-close");
    let film = theirs(&folder);
    let (mut app, own) = about_to_open(&folder, &film.path);
    save(&mut app);
    app.apply_file_choice(FileMenuChoice::Open);
    film.while_it_is_read(|| {
        edit_document(&mut app, 3.0);
        app.save
            .request_close(&mut app.controller, &mut app.save_events);
        assert!(app.save.opening().is_none());
        assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
        app.apply_unsaved_answer(UnsavedAnswer::Save);
        wait_for_save(&mut app);
        assert!(app.save.take_close_approval());
    });
    assert_eq!(markers_in(&own), 3);
}

/// Свою версию отложили копией, а чужую открыть не вышло или передумали. Работа по-прежнему в проекте, и копия ей не нужна, как только та
/// ляжет в свой файл.
#[test]
fn a_copy_made_for_nothing_is_cleared_away() {
    for is_given_up in [false, true] {
        let folder = TempDir::new("opening-spare-copy");
        let own = folder.file("own.fcreator");
        let mut app = saved_and_edited(&own, writer());
        let places = SafePlaces::within(folder.path());
        app.keep_copies_in(places.clone());
        fs::write(&own, "not a project any more").unwrap();
        save(&mut app);
        app.answer_file_question(FileChoice::OpenTheirs);
        while app.save.is_writing() {
            std::thread::sleep(Duration::from_millis(1));
        }
        app.pump_save();
        if is_given_up {
            app.save.stop_opening(&mut app.save_events);
        }
        app.wait_for_opening();
        assert_eq!(app.document().markers().len(), 2, "своё на месте");
        assert_eq!(places.untold(&[]).len(), 1, "и копия пока цела");
        save(&mut app);
        app.answer_file_question(FileChoice::Replace);
        wait_for_save(&mut app);
        assert_eq!(markers_in(&own), 2);
        assert_eq!(places.untold(&[]), [] as [PathBuf; 0], "{is_given_up}");
    }
}

/// Попросили чужую версию, а пока своя ложилась копией, захотели открыть совсем другой проект. Последнее слово и есть последнее.
#[test]
fn the_latest_wish_wins() {
    let folder = TempDir::new("opening-latest-wish");
    let (own, other) = (folder.file("own.fcreator"), folder.file("other.fcreator"));
    fs::write(&other, foreign(7)).unwrap();
    let mut app = saved_and_edited(&own, writer());
    app.keep_copies_in(SafePlaces::within(folder.path()));
    fs::write(&own, foreign(5)).unwrap();
    save(&mut app);
    app.answer_file_question(FileChoice::OpenTheirs);
    app.save
        .request_open_file(other.clone(), &mut app.controller, &mut app.save_events);
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    wait_for_save(&mut app);
    assert_eq!(app.save.location(), Some(&*other));
    assert_eq!(app.document().markers().len(), 7);
}

/// Программу запустили с файлом на зависшем диске: окно открывается, говорит, чего ждёт, и чужая правка пустого проекта ему не помеха.
#[test]
fn a_window_started_with_a_slow_file_opens_at_once() {
    let folder = TempDir::new("opening-at-start");
    let film = theirs(&folder);
    let mut app = app_with_files(None, None, writer());
    let context = Context::default();
    let path = film.path.clone();
    app.save
        .open_at_start(path, &mut app.controller, &mut app.save_events);
    film.while_it_is_read(|| {
        wait_until_it_is_told(&app);
        let title = notices::opening_title("theirs.fcreator");
        assert!(asks(&context, &mut app, &title));
    });
    app.wait_for_opening();
    assert_eq!(app.save.location(), Some(&*film.path));
    assert_eq!(app.document().markers().len(), 5);
}

/// Пока файл читали, на месте проекта оказался другой. Человек просил открыть файл вместо прежнего, а не вместо этого.
#[test]
fn a_late_file_does_not_take_the_place_of_another_project() {
    let folder = TempDir::new("opening-replaced");
    let film = theirs(&folder);
    let (mut app, _) = about_to_open(&folder, &film.path);
    save(&mut app);
    app.apply_file_choice(FileMenuChoice::Open);
    film.while_it_is_read(|| {
        let another = Next::New(Box::new(Project::new(Default::default())));
        let parting = app.controller.host().parting_with_all();
        app.apply_save_events(&mut vec![coming(another, parting)]);
        assert!(app.save.opening().is_none());
    });
    app.wait_for_opening();
    assert_eq!(app.save.location(), None);
    assert_eq!(app.document().markers().len(), 0);
}
