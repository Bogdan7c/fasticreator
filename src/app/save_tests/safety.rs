//! Страховочные копии: несохранённая работа старше срока всегда есть на диске, а лишнего там не бывает.
use super::{
    close::saved_and_edited,
    foreign::{close_without_saving, foreign, markers_in, save, writer},
    *,
};
use crate::{
    app::{Farewell, UnsavedAnswer},
    preferences::{UnsavedWorkSettings, touched::Touched},
    saving::SafetyCopies,
    session::project::{LeftCopy, Lifetime, SafePlaces, Step, slow_file::SlowFile},
    ui::{confirm::CopyAnswer, notices, settings::SettingsAction},
};
use std::{
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};

const PATIENCE: Duration = Duration::from_secs(60);

fn copy_is_due(app: &mut EditorApp) {
    app.save.copy_is_due();
    wait_for_save(app);
}

/// Диск, который не отвечает, пока не разрешат.
struct HungDisk {
    reached: mpsc::Sender<()>,
    may_go_on: mpsc::Receiver<()>,
}

impl ProjectWriter for HungDisk {
    fn write(
        &self,
        path: &Path,
        bytes: &[u8],
        over: Over,
    ) -> Result<SystemTime, crate::project_file::WriteError> {
        self.reached.send(()).unwrap();
        self.may_go_on.recv_timeout(PATIENCE).unwrap();
        AtomicProjectWriter::new().write(path, bytes, over)
    }
}

/// Новый проект и папка, куда ложатся его копии.
fn nameless(own: &TempDir) -> (EditorApp, SafePlaces) {
    let places = SafePlaces::within(own.path());
    let mut app = app_with_files(None, None, writer());
    app.keep_copies_in(places.clone());
    (app, places)
}

fn files_in(own: &TempDir) -> Vec<String> {
    let Ok(names) = fs::read_dir(own.file("Unsaved projects")) else {
        return Vec::new();
    };
    let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.filter(|name| !name.starts_with('.')).collect()
}

/// Час работы без имени: копия всё это время одна, последняя. Не правили — не пишут ничего. Сохранили — копий не осталось.
#[test]
fn work_without_a_name_is_copied_aside_while_it_changes() {
    let (own, folder) = (
        TempDir::new("safety-nameless"),
        TempDir::new("safety-named"),
    );
    let (mut app, places) = nameless(&own);
    copy_is_due(&mut app);
    assert!(files_in(&own).is_empty(), "беречь ещё нечего");
    for minute in 1..=5_u32 {
        edit_document(&mut app, f64::from(minute));
        copy_is_due(&mut app);
        let kept = places.untold(&[]);
        assert_eq!(files_in(&own).len(), 1, "{kept:?}");
        assert_eq!(markers_in(&kept[0]), minute as usize);
        let written_at = fs::metadata(&kept[0]).unwrap().modified().unwrap();
        copy_is_due(&mut app);
        assert_eq!(places.untold(&[]), kept);
        let again = fs::metadata(&kept[0]).unwrap().modified().unwrap();
        assert_eq!(again, written_at, "записали то же самое ещё раз");
    }
    app.save.use_picker(Box::new(ScriptedPicker {
        open: None,
        save: Some(folder.file("film.fcreator")),
        save_calls: AtomicUsize::new(0),
        media: Vec::new(),
    }));
    save(&mut app);
    assert!(files_in(&own).is_empty());
    copy_is_due(&mut app);
    assert!(files_in(&own).is_empty(), "всё уже в файле");
}

/// Правку отменили, и проект снова такой, какой лежит в файле. Копия с отменённым человеку ни к чему.
#[test]
fn a_copy_of_what_was_undone_does_not_stay() {
    let (own, folder) = (
        TempDir::new("safety-undone"),
        TempDir::new("safety-undone-film"),
    );
    let mut app = saved_and_edited(&folder.file("film.fcreator"), writer());
    app.keep_copies_in(SafePlaces::within(own.path()));
    copy_is_due(&mut app);
    assert_eq!(files_in(&own).len(), 1);
    app.apply_actions(vec![EditorAction::Undo]);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    copy_is_due(&mut app);
    assert!(files_in(&own).is_empty());
}

/// Рука ведёт ползунок, а срок вышел. Её движения не ждут, и в копию оно не попадает: подтверждённая работа ложится без него.
#[test]
fn a_moving_hand_is_neither_waited_for_nor_copied() {
    let own = TempDir::new("safety-hand");
    let (mut app, places) = nameless(&own);
    edit_document(&mut app, 1.0);
    app.controller.begin_gesture().unwrap();
    edit_document(&mut app, 2.0);
    assert!(app.controller.gesture_active());
    copy_is_due(&mut app);
    assert!(app.controller.gesture_active());
    assert_eq!(markers_in(&places.untold(&[])[0]), 1);
}

/// Файл есть, а писать в него нельзя или не велено. Работа всё равно на диске, а сам файл не тронут.
#[test]
fn a_file_that_cannot_be_written_does_not_cost_the_work() {
    for is_changed_outside in [false, true] {
        let (own, folder) = (TempDir::new("safety-file"), TempDir::new("safety-film"));
        let path = folder.file("film.fcreator");
        // Автосохранение здесь выключено, и одна метка в файл не попала.
        let mut app = saved_and_edited(&path, writer());
        let places = SafePlaces::within(own.path());
        app.keep_copies_in(places.clone());
        if is_changed_outside {
            fs::write(&path, foreign(5)).unwrap();
            save(&mut app);
            assert!(app.save.asks_now());
        }
        let before = fs::read(&path).unwrap();
        copy_is_due(&mut app);
        assert_eq!(markers_in(&places.untold(&[])[0]), 2);
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

/// Диск под файлом завис посреди записи, и писарь ждёт его. Копии ложатся по сроку и тогда: одна за другой, пока правят.
#[test]
fn a_hung_file_does_not_stop_the_copies() {
    let (own, folder) = (
        TempDir::new("safety-hung"),
        TempDir::new("safety-hung-film"),
    );
    let (reached, writes) = mpsc::channel();
    let (proceed, may_go_on) = mpsc::channel();
    let hung = HungDisk { reached, may_go_on };
    let mut app = app_with_files(None, Some(folder.file("film.fcreator")), Box::new(hung));
    let places = SafePlaces::within(own.path());
    app.keep_copies_in(places.clone());
    app.save.keep_copies(SafetyCopies {
        is_on: true,
        every: Duration::from_millis(50),
    });
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    writes.recv_timeout(PATIENCE).unwrap();
    for marks in 1..=3 {
        let deadline = Instant::now() + PATIENCE;
        let lies = |path: &PathBuf| {
            load_document(path).is_ok_and(|own| own.document.markers().len() == marks)
        };
        while !places.untold(&[]).first().is_some_and(lies) {
            assert!(Instant::now() < deadline, "копии нет, а меток {marks}");
            std::thread::sleep(Duration::from_millis(2));
        }
        edit_document(&mut app, marks as f64 + 1.0);
    }
    assert!(app.save.is_writing(), "файл так и не записан");
    app.save.keep_copies(SafetyCopies::OFF);
    proceed.send(()).unwrap();
    wait_for_save(&mut app);
}

/// Сроки у автосохранения и копий одни. Пока файл пишется, копий не заводят вовсе: одну и ту же работу дважды не пишут.
#[test]
fn copies_give_way_to_the_autosave() {
    let (own, folder) = (
        TempDir::new("safety-second"),
        TempDir::new("safety-second-film"),
    );
    let path = folder.file("film.fcreator");
    let copied = Arc::<Mutex<usize>>::default();
    let places = SafePlaces::within(own.path()).on_disk(|| PATIENCE, {
        let copied = copied.clone();
        move |step: Step, _: &Path| {
            *copied.lock().unwrap() += usize::from(step == Step::Copy);
            Ok(())
        }
    });
    let mut app = app_with_files(None, Some(path.clone()), writer());
    save(&mut app);
    app.keep_copies_in(places);
    let every = Duration::from_millis(40);
    app.save.save_itself(Autosaving { is_on: true, every });
    app.save.keep_copies(SafetyCopies { is_on: true, every });
    for marks in 1..=10 {
        edit_document(&mut app, marks as f64);
        let deadline = Instant::now() + PATIENCE;
        while markers_in(&path) < marks {
            assert!(Instant::now() < deadline, "автосохранение не пишет");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert_eq!(*copied.lock().unwrap(), 0);
}

/// Положить копию некуда. Об этом говорят, и один раз, а не каждые полминуты. Место нашлось — работа ложится, и следующая беда снова новость.
#[test]
fn no_room_for_a_copy_is_told_once() {
    use std::os::unix::fs::PermissionsExt as _;
    let own = TempDir::new("safety-no-room");
    let (mut app, places) = nameless(&own);
    let allow = |mode| {
        fs::set_permissions(own.path(), fs::Permissions::from_mode(mode)).unwrap();
    };
    allow(0o500);
    edit_document(&mut app, 1.0);
    copy_is_due(&mut app);
    let notice = app.state.last_notice.take().unwrap();
    assert!(notice.contains("No safety copy"), "{notice}");
    assert!(notice.contains("Save the project"), "{notice}");
    copy_is_due(&mut app);
    assert_eq!(app.state.last_notice, None, "сказали второй раз");
    allow(0o700);
    copy_is_due(&mut app);
    assert_eq!(markers_in(&places.untold(&[])[0]), 1);
    assert_eq!(app.state.last_notice, None);
}

/// «Don't save» — решение человека: копия лежит, но о ней не спрашивают, и даже ту, что дописали уже после ответа. Вышел срок — её убирают. А копию,
/// которую ему показали в папке, не трогают: он знает, что она там.
#[test]
fn discarded_work_waits_its_days_and_goes() {
    let own = TempDir::new("safety-discarded");
    let (mut app, places) = nameless(&own);
    edit_document(&mut app, 1.0);
    copy_is_due(&mut app);
    close_without_saving(&mut app);
    assert_eq!(files_in(&own).len(), 1, "передумать ещё можно");
    assert!(places.untold(&[]).is_empty(), "об этом не спрашивают");

    let (mut app, _) = nameless(&own);
    edit_document(&mut app, 1.0);
    edit_document(&mut app, 2.0);
    copy_is_due(&mut app);
    let shown = places.untold(&[]).remove(0);
    let print = crate::project_file::FilePrint::on_disk(&shown)
        .unwrap()
        .unwrap();
    app.controller.home().is_told_about(&LeftCopy {
        path: shown.clone(),
        print,
    });
    // Это окно осталось жить: копия у него своя.
    let month = Duration::from_secs(30 * 24 * 60 * 60);
    let launch = || {
        let mut next = app_with_files(None, None, writer());
        next.keep_copies_in(places.clone());
        places.clone().keeping_discarded_for(month).untold(&[])
    };
    launch();
    assert_eq!(files_in(&own).len(), 2, "срок ещё не вышел");
    for entry in fs::read_dir(own.file("Unsaved projects")).unwrap() {
        let path = entry.unwrap().path();
        let long_ago = SystemTime::now() - month - Duration::from_secs(60);
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(long_ago).unwrap();
    }
    launch();
    assert_eq!(
        files_in(&own),
        [shown.file_name().unwrap().to_str().unwrap()]
    );
}

/// Человек уже ответил «Don't save», и окно закрывается, а копию в этот миг ещё пишут. Дописали — она того же, от чего отказались: спрашивать о ней не
/// станут.
#[test]
fn a_copy_finished_after_the_answer_is_discarded_too() {
    let own = TempDir::new("safety-late-answer");
    let (reached, comes) = mpsc::channel();
    let (go_on, may_go_on) = mpsc::channel::<()>();
    let may_go_on = Mutex::new(may_go_on);
    let places = SafePlaces::within(own.path());
    let mut app = app_with_files(None, None, writer());
    app.keep_copies_in(places.clone().on_disk(
        || PATIENCE,
        move |step, _| {
            if step == Step::Copy {
                reached.send(()).unwrap();
                may_go_on.lock().unwrap().recv().unwrap();
            }
            Ok(())
        },
    ));
    edit_document(&mut app, 1.0);
    app.save.copy_is_due();
    comes.recv_timeout(PATIENCE).unwrap();
    app.controller.home().part_with_copies();
    go_on.send(()).unwrap();
    wait_for_save(&mut app);
    app.controller.home().wait_until_tidy();
    assert_eq!(files_in(&own).len(), 1);
    assert!(places.untold(&[]).is_empty());
}

/// Вопрос называет не только имя, но и время: иначе непонятно, что предлагают.
#[test]
fn the_question_says_when_the_work_was_kept() {
    let own = TempDir::new("safety-when");
    let (mut app, places) = nameless(&own);
    edit_document(&mut app, 1.0);
    assert_eq!(app.end_by_system(), Farewell::Done);
    let (mut next, _) = nameless(&own);
    assert_eq!(places.untold(&[]).len(), 1);
    let context = Context::default();
    let _ = run_frame(&context, &mut next, Vec::new(), 1.0);
    let texts = run_frame(&context, &mut next, Vec::new(), 1.1);
    assert!(texts.iter().any(|text| text == notices::KEPT_COPY_TITLE));
    let says_when = |text: &String| text.contains("\u{201c}Untitled\u{201d}, today at ");
    assert!(texts.iter().any(says_when), "{texts:?}");
    next.answer_copy_question(CopyAnswer::Open);
    next.wait_for_opening();
    assert_eq!(next.document().markers().len(), 1);
    next.request_close();
    next.apply_unsaved_answer(UnsavedAnswer::Cancel);
}

/// Открыли второе окно, а в первом несохранённая работа. Она там под рукой, и предлагать её второму окну нельзя. Первое убили — теперь она осталась.
#[test]
fn the_work_of_a_living_window_is_not_offered_to_another() {
    let own = TempDir::new("safety-two-windows");
    let (mut first, places) = nameless(&own);
    edit_document(&mut first, 1.0);
    copy_is_due(&mut first);
    edit_document(&mut first, 2.0);
    copy_is_due(&mut first);
    assert!(places.untold_now(&[]).is_empty(), "за ней сидят");
    drop(first);
    let left = places.untold_now(&[]);
    assert_eq!(left.len(), 1);
    assert_eq!(markers_in(&left[0]), 2);
}

/// Личная папка молчит, а во временной лежит копия. О ней спрашивают сразу. Ответили, папка проснулась — спросят и о том, что в ней: до следующего запуска
/// это не ждёт, а под рукой человека вопрос не меняется.
#[test]
fn a_folder_that_answers_late_is_asked_about_later() {
    let (own, shared) = (TempDir::new("safety-slow"), TempDir::new("safety-quick"));
    let quick = SafePlaces::of(None, [shared.path().to_owned()]).that_live(Lifetime::Lasting);
    let slow = SafePlaces::within(own.path());
    let kept = [(&quick, 1_u32), (&slow, 2)].map(|(places, marks)| {
        let mut app = app_with_files(None, None, writer());
        app.keep_copies_in(places.clone());
        (1..=marks).for_each(|second| edit_document(&mut app, f64::from(second)));
        assert_eq!(app.end_by_system(), Farewell::Done);
        places.untold(&[]).remove(0)
    });
    let note = kept[1].with_file_name(".Untitled.fcreator.note");
    let inside = fs::read(&note).unwrap();
    fs::remove_file(&note).unwrap();
    let note = SlowFile::at(note, inside);

    let mut next = app_with_files(None, None, writer());
    let both = SafePlaces::of(Some(own.path().to_owned()), [shared.path().to_owned()]);
    next.keep_copies_in(both.that_live(Lifetime::Lasting));
    let context = Context::default();
    let asks = |app: &mut EditorApp, time: f64| {
        let _ = run_frame(&context, app, Vec::new(), time);
        let texts = run_frame(&context, app, Vec::new(), time + 0.1);
        texts.iter().any(|text| text == notices::KEPT_COPY_TITLE)
    };
    assert!(asks(&mut next, 1.0));
    note.while_it_is_read(|| ());
    let deadline = Instant::now() + PATIENCE;
    while next.left_over.is_searching() {
        assert!(Instant::now() < deadline, "папка так и молчит");
        next.follow_left_over();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        next.left_over.offered().unwrap(),
        [kept[0].clone()],
        "под рукой"
    );
    next.answer_copy_question(CopyAnswer::Later);
    assert!(asks(&mut next, 2.0), "о второй так и не спросили");
    assert_eq!(next.left_over.offered().unwrap(), [kept[1].clone()]);
    next.answer_copy_question(CopyAnswer::Open);
    next.wait_for_opening();
    assert_eq!(next.document().markers().len(), 2);
}

/// Выключили страховочные копии — их больше нет, и срок человек выбирает сам. Делают это в окне настроек.
#[test]
fn the_choice_of_the_person_is_obeyed() {
    let own = TempDir::new("safety-choice");
    let (mut app, _) = nameless(&own);
    let usual = app.workspace.settings().unsaved_work;
    assert_eq!(app.controller.home().safety_copies(), usual.copies());
    assert!(usual.copies().is_on);
    let context = Context::default();
    for wanted in [
        UnsavedWorkSettings {
            safety_copies: false,
            ..usual
        },
        UnsavedWorkSettings {
            every_seconds: 120,
            ..usual
        },
    ] {
        let current = app.workspace.settings().unsaved_work;
        let touched = Touched::between(current, wanted).unwrap();
        app.apply_setting(SettingsAction::SetUnsavedWork(touched), &context);
        assert_eq!(app.controller.home().safety_copies(), wanted.copies());
    }
}
