//! Ctrl+S, нажатый посреди другой записи. Просьба уходит писарю сразу, и следующего кадра она не ждёт: окно могли и свернуть.
use super::{
    foreign::{foreign, markers_in, save, writer},
    left_over::Suggested,
    safety::HungDisk,
    *,
};
use crate::session::project::{Destination, Next, Saving};
use kernel::{Cause, Host};
use std::{
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};

const PATIENCE: Duration = Duration::from_secs(60);

/// Проект в файле, и он только что начал сохранять себя сам, а диск держит запись. `writes` говорит о каждой начатой, а продолжают её по `proceed`.
fn held_by_the_autosave(path: &Path) -> (EditorApp, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (reached, writes) = mpsc::channel();
    let (proceed, may_go_on) = mpsc::channel();
    let hung = HungDisk { reached, may_go_on };
    let mut app = app_with_files(None, Some(path.to_owned()), Box::new(hung));
    edit_document(&mut app, 1.0);
    proceed.send(()).unwrap();
    save(&mut app);
    writes.recv_timeout(PATIENCE).unwrap();
    app.save.save_itself(Autosaving {
        is_on: true,
        every: Duration::from_secs(600),
    });
    edit_document(&mut app, 2.0);
    app.save.time_is_up();
    writes.recv_timeout(PATIENCE).unwrap();
    (app, writes, proceed)
}

/// Ctrl+S нажали, пока проект сохранял себя сам, и окно тут же свернули: кадров больше нет. Запись, о которой просили, всё равно начнётся и дойдёт до файла.
#[test]
fn a_save_asked_for_meanwhile_needs_no_frame() {
    let folder = TempDir::new("safety-minimized");
    let path = folder.file("film.fcreator");
    let (mut app, writes, proceed) = held_by_the_autosave(&path);
    edit_document(&mut app, 3.0);
    app.apply_file_choice(FileMenuChoice::Save);
    proceed.send(()).unwrap();
    proceed.send(()).unwrap();
    writes
        .recv_timeout(Duration::from_secs(20))
        .expect("без кадра запись не началась");
    let until = Instant::now() + PATIENCE;
    while markers_in(&path) != 3 {
        assert!(Instant::now() < until, "в файл не легло");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// «Сохранить как», пока проект пишут: человек называет это место.
fn choose_while_it_is_written(app: &mut EditorApp, place: &Path) {
    app.save.use_picker(Box::new(Suggested {
        offered: Arc::default(),
        answer: Some(place.to_owned()),
    }));
    app.apply_file_choice(FileMenuChoice::SaveAs);
    let until = Instant::now() + PATIENCE;
    while app.save.dialog_open() {
        assert!(Instant::now() < until, "диалог не ответил");
        app.pump_save();
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// То же, а место назвали в диалоге: «Сохранить как» тоже ждёт конца чужой записи, а не следующего кадра.
#[test]
fn a_place_chosen_meanwhile_needs_no_frame() {
    let folder = TempDir::new("safety-chosen-minimized");
    let (path, other) = (folder.file("film.fcreator"), folder.file("other.fcreator"));
    let (mut app, _writes, proceed) = held_by_the_autosave(&path);
    choose_while_it_is_written(&mut app, &other);
    let until = Instant::now() + PATIENCE;
    proceed.send(()).unwrap();
    proceed.send(()).unwrap();
    while !other.exists() {
        let has_time = Instant::now() < until;
        assert!(has_time, "без кадра запись не началась");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(markers_in(&other), 2);
}

/// Пока просьба ждала автосохранения, файл подменила другая программа. Поверх чужого не пишут и тогда, когда об этом просили заранее.
#[test]
fn a_waiting_save_does_not_cover_a_foreign_file() {
    let folder = TempDir::new("safety-waiting-foreign");
    let path = folder.file("film.fcreator");
    let (mut app, writes, proceed) = held_by_the_autosave(&path);
    edit_document(&mut app, 3.0);
    app.apply_file_choice(FileMenuChoice::Save);
    proceed.send(()).unwrap();
    let until = Instant::now() + PATIENCE;
    while writes.try_recv().is_err() {
        assert!(Instant::now() < until, "вторая запись не началась");
        app.pump_save();
        std::thread::sleep(Duration::from_millis(2));
    }
    fs::write(&path, foreign(7)).unwrap();
    proceed.send(()).unwrap();
    wait_for_save(&mut app);
    assert_eq!(markers_in(&path), 7, "чужое затёрли");
    assert!(app.save.stuck().is_some(), "о беде не сказали");
}

/// Диск держит прежнюю запись дольше положенного. Человеку, который нажал Ctrl+S, говорят об этом один раз, а просьбу не бросают: отпустит диск — она дойдёт до файла.
#[test]
fn a_save_that_waits_too_long_is_told_about_and_still_done() {
    let folder = TempDir::new("safety-waits-long");
    let path = folder.file("film.fcreator");
    let (mut app, _writes, proceed) = held_by_the_autosave(&path);
    edit_document(&mut app, 3.0);
    app.apply_file_choice(FileMenuChoice::Save);
    app.state.last_notice = None;
    let asked = Instant::now();
    while app.state.last_notice.is_none() {
        assert!(asked.elapsed() < PATIENCE, "человек так и не узнал");
        app.pump_save();
        std::thread::sleep(Duration::from_millis(5));
    }
    let notice = app.state.last_notice.take().unwrap();
    assert!(notice.contains("still busy"), "{notice}");
    assert!(asked.elapsed() >= Duration::from_secs(9), "рано");
    proceed.send(()).unwrap();
    proceed.send(()).unwrap();
    wait_for_save(&mut app);
    assert_eq!(markers_in(&path), 3);
    assert_eq!(app.state.last_notice.as_deref(), Some("Project saved."));
}

/// Проект сохраняют на диск, который завис, и начинают новый: прежний отложен, терять больше нечего. Окно закрывают — и программа кончается, а не ждёт этого диска вечно.
#[test]
fn a_closed_window_does_not_wait_for_a_hung_file_forever() {
    let folder = TempDir::new("in-turn-closed");
    let (app, _writes, _proceed) = held_by_the_autosave(&folder.file("film.fcreator"));
    let (host, home) = (app.controller.host(), app.controller.home());
    let another = Next::New(Box::new(Project::new(Default::default())));
    home.replace(host, another, host.parting_with_all())
        .unwrap();
    // Диск проверки отпускает запись сам, но куда позже.
    let closed = Instant::now();
    drop(app);
    let waited = closed.elapsed();
    assert!(waited < Duration::from_secs(25), "{waited:?}");
}

/// Запись, которую начала программа и ещё не кончила.
fn begun_by_a_program(app: &EditorApp, to: Destination) -> (Host, Saving) {
    let (host, home) = (app.controller.host(), app.controller.home());
    let turn = host.project_turn();
    let saving = home.begin_save(host, to, turn, None, Cause::kernel());
    (host.clone(), saving.ok().unwrap())
}

fn wait_for_notice(app: &mut EditorApp) -> String {
    let until = Instant::now() + PATIENCE;
    loop {
        app.pump_save();
        if let Some(notice) = app.state.last_notice.take() {
            return notice;
        }
        assert!(Instant::now() < until, "человек так и не узнал");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Прежний отказ новой просьбы не глушит. Человек сохранял, и диск не дал; теперь файл пишет программа, и посреди её записи он просит снова.
#[cfg(unix)]
#[test]
fn a_former_refusal_does_not_silence_a_new_request() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = TempDir::new("in-turn-former");
    let path = folder.file("film.fcreator");
    let mut app = app_with_files(None, Some(path.clone()), writer());
    edit_document(&mut app, 1.0);
    save(&mut app);
    edit_document(&mut app, 2.0);
    let allow =
        |mode| fs::set_permissions(folder.path(), fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    save(&mut app);
    allow(0o700);
    assert_eq!(markers_in(&path), 1, "диск не дал");
    let (host, slow) = begun_by_a_program(&app, Destination::OwnFile);
    edit_document(&mut app, 3.0);
    app.apply_file_choice(FileMenuChoice::Save);
    app.state.last_notice = None;
    slow.carry_out(&host, &AtomicProjectWriter::new()).unwrap();
    wait_for_save(&mut app);
    assert_eq!(markers_in(&path), 3);
    assert_eq!(app.state.last_notice.as_deref(), Some("Project saved."));
}

/// Файл всё это время пишет программа, и записи её не видно конца. Человеку отвечают, а не молчат; отпустили файл — сохранить можно снова.
#[test]
fn a_save_behind_an_endless_write_is_refused_by_name() {
    let folder = TempDir::new("in-turn-endless");
    let path = folder.file("film.fcreator");
    let mut app = app_with_files(None, Some(path.clone()), writer());
    edit_document(&mut app, 1.0);
    save(&mut app);
    let (host, slow) = begun_by_a_program(&app, Destination::OwnFile);
    edit_document(&mut app, 2.0);
    app.state.last_notice = None;
    app.apply_file_choice(FileMenuChoice::Save);
    let notice = wait_for_notice(&mut app);
    assert!(notice.contains("cannot be written right now"), "{notice}");
    assert!(!app.save.is_writing());
    slow.carry_out(&host, &AtomicProjectWriter::new()).unwrap();
    assert_eq!(markers_in(&path), 1);
    save(&mut app);
    assert_eq!(markers_in(&path), 2);
}

/// У проекта ещё нет файла, и место ему искала программа, но её запись сорвалась. Человек нажал Ctrl+S посреди неё: теперь место спрашивают у него.
#[test]
fn a_save_without_a_place_asks_for_it_in_its_turn() {
    let folder = TempDir::new("in-turn-nameless");
    let (film, other) = (folder.file("film.fcreator"), folder.file("other.fcreator"));
    let mut app = app_with_files(None, None, writer());
    let offered = Arc::<Mutex<Vec<PathBuf>>>::default();
    app.save.use_picker(Box::new(Suggested {
        offered: offered.clone(),
        answer: Some(other.clone()),
    }));
    edit_document(&mut app, 1.0);
    let (host, slow) = begun_by_a_program(&app, Destination::free(&film));
    // О чужой записи окно узнаёт вместе с любой новостью.
    edit_document(&mut app, 2.0);
    app.apply_file_choice(FileMenuChoice::Save);
    assert!(offered.lock().unwrap().is_empty());
    fs::write(&film, "their work").unwrap();
    slow.carry_out(&host, &AtomicProjectWriter::new())
        .unwrap_err();
    let until = Instant::now() + PATIENCE;
    while !other.exists() {
        assert!(Instant::now() < until, "места так и не спросили");
        app.pump_save();
        std::thread::sleep(Duration::from_millis(2));
    }
    wait_for_save(&mut app);
    assert_eq!(markers_in(&other), 2);
    assert_eq!(offered.lock().unwrap().len(), 1);
    assert_eq!(fs::read(&film).unwrap(), b"their work");
}

/// Просили, пока писали один проект, а когда очередь дошла, открыт был уже другой. Просьба была не о нём: его никуда не пишут, место прежнего ему не достаётся, и нового не
/// спрашивают.
#[test]
fn a_request_about_a_project_that_is_gone_goes_to_nobody() {
    for is_place_named in [true, false] {
        let folder = TempDir::new("in-turn-gone");
        let (film, other) = (folder.file("film.fcreator"), folder.file("other.fcreator"));
        let (mut app, writes, proceed) = held_by_the_autosave(&film);
        match is_place_named {
            true => choose_while_it_is_written(&mut app, &other),
            false => app.apply_file_choice(FileMenuChoice::Save),
        }
        let asked = Arc::<Mutex<Vec<PathBuf>>>::default();
        app.save.use_picker(Box::new(Suggested {
            offered: asked.clone(),
            answer: Some(other.clone()),
        }));
        let (host, home) = (app.controller.host().clone(), app.controller.home().clone());
        let another = Next::New(Box::new(Project::new(Default::default())));
        home.replace(&host, another, host.parting_with_all())
            .unwrap();
        proceed.send(()).unwrap();
        proceed.send(()).unwrap();
        wait_for_save(&mut app);
        assert!(!other.exists(), "записали чужой проект");
        assert!(home.chosen().is_none() && home.path().is_none());
        assert!(asked.lock().unwrap().is_empty() && !app.save.dialog_open());
        assert!(writes.try_recv().is_err(), "писали ещё раз");
    }
}
