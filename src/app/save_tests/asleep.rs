//! Окно спит, пока ему отвечают: человек выбирает файл, диск пишет или читает проект. Разбудить его обязан тот, кто ответил.
use super::{
    close::{GatedWriter, saved_and_edited},
    foreign::{foreign, markers_in},
    really_saved::saved,
    silent_disk::{SOON, silent_under},
    *,
};
use crate::{
    app::{asleep::Sleeper, tests::text_center},
    saving::SafetyCopies,
    session::{project::slow_file::SlowFile, works::fake::Gate},
    ui::notices,
};
use document::disk::{
    Touch,
    watched::{Watches, watch},
};
use kernel::{Host, ProjectTurn};
use std::{
    io::{self, Write as _},
    path::Path,
    sync::{Arc, mpsc},
    time::Instant,
};

/// Диалог, в котором человек думает, пока проверка не откроет ворота. Файла нет — диалог на этом падает.
struct Thoughtful {
    gate: Gate,
    chosen: Option<PathBuf>,
}

impl Thoughtful {
    fn chooses(&self) -> PathBuf {
        self.gate.pass();
        let Some(chosen) = &self.chosen else {
            std::panic::resume_unwind(Box::new("диалог упал"));
        };
        chosen.clone()
    }
}

impl FilePicker for Thoughtful {
    fn waits_for_human(&self) -> bool {
        true
    }
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        Some(self.chooses())
    }
    fn pick_project_to_save(&self, _: &Path) -> Option<PathBuf> {
        Some(self.chooses())
    }
    fn pick_media_files(&self) -> Vec<PathBuf> {
        vec![self.chooses()]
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

fn writer() -> Box<AtomicProjectWriter> {
    Box::new(AtomicProjectWriter::new())
}

/// Сохраняет в файл, который человек ещё выбирает. Выбор кончился — дальше всё делается само, сколько бы в нём ни было шагов.
#[test]
fn a_chosen_file_wakes_the_window() {
    let folder = TempDir::new("asleep-dialog");
    let path = folder.file("film.fcreator");
    let gate = Gate::default();
    let mut app = EditorApp::for_tests(AppConfig::default());
    let picker = Thoughtful {
        gate: gate.clone(),
        chosen: Some(path.clone()),
    };
    app.attach_save_flow(writer(), Box::new(picker));
    edit_document(&mut app, 1.0);
    // Страховочная копия по своему сроку разбудила бы окно и без диалога.
    app.save.keep_copies(SafetyCopies::OFF);
    let mut window = Sleeper::with(app);
    window.app.apply_file_choice(FileMenuChoice::Save);
    gate.wait_for_work();
    window.falls_asleep();
    assert!(window.app.save.dialog_open());
    gate.open();
    window.wakes_up_to("записанного проекта", |window| {
        window.app.controller.save_state() == SaveState::Saved
    });
    window.falls_asleep();
    assert!(!window.app.save.is_waiting(), "дело осталось незаконченным");
    assert_eq!(load_document(&path).unwrap().document.markers().len(), 1);
}

/// Диалог упал или от него отказались в самом окне: это тот же отказ от выбора, и окно о нём узнаёт.
#[test]
fn a_dialog_that_is_gone_wakes_the_window() {
    for is_given_up in [false, true] {
        let gate = Gate::default();
        let mut app = EditorApp::for_tests(AppConfig::default());
        let picker = Thoughtful {
            gate: gate.clone(),
            chosen: None,
        };
        app.attach_save_flow(writer(), Box::new(picker));
        let mut window = Sleeper::with(app);
        window.app.save.ask_for_file(FilePurpose::ImportMedia);
        gate.wait_for_work();
        window.falls_asleep();
        if is_given_up {
            window.app.save.give_up_on_dialog();
        } else {
            gate.open();
        }
        window.wakes_up_to("закрытого диалога", |window| {
            !window.app.save.dialog_open()
        });
        gate.open();
    }
}

/// Проект открывают с медленного диска. Окно спит, само говорит, что открытие затянулось, и просыпается, когда файл дочитан.
#[test]
fn a_project_read_at_last_wakes_the_window() {
    let folder = TempDir::new("asleep-opening");
    let film = SlowFile::at(folder.file("theirs.fcreator"), foreign(5));
    let mut app = app_with_files(Some(film.path.clone()), None, writer());
    app.config.layout.works.appears_after = Duration::from_millis(50);
    let mut window = Sleeper::with(app);
    window.app.apply_file_choice(FileMenuChoice::Open);
    let mut disk = film.hold();
    window.falls_asleep();
    let title = notices::opening_title("theirs.fcreator");
    assert!(
        text_center(&window.shown.shapes, &title).is_some(),
        "о долгом открытии так и не сказали"
    );
    disk.write_all(&foreign(5)).unwrap();
    drop(disk);
    window.wakes_up_to("открытого проекта", |window| {
        window.app.document().markers().len() == 5
    });
    window.falls_asleep();
    assert!(window.app.save.opening().is_none());
}

/// Человек просит новый проект и соглашается сохранить прежний. Диск пишет долго, окно спит, а записано — новый проект встаёт на место без единого движения руки.
#[test]
fn a_write_that_ended_wakes_the_window_and_what_waited_for_it() {
    let folder = TempDir::new("asleep-write");
    let own = folder.file("own.fcreator");
    let mut app = saved_and_edited(&own, writer());
    let (started, writes) = mpsc::channel();
    let (proceed, permission) = mpsc::channel();
    let gated = GatedWriter {
        started,
        proceed: permission.into(),
    };
    let nobody = ScriptedPicker {
        open: None,
        save: None,
        save_calls: AtomicUsize::new(0),
        media: Vec::new(),
    };
    app.attach_save_flow(Box::new(gated), Box::new(nobody));
    let mut window = Sleeper::with(app);
    window.app.apply_file_choice(FileMenuChoice::New);
    window.app.apply_unsaved_answer(UnsavedAnswer::Save);
    writes.recv_timeout(Duration::from_secs(5)).unwrap();
    window.falls_asleep();
    assert!(window.app.save.is_waiting());
    proceed.send(()).unwrap();
    window.wakes_up_to("нового проекта", |window| {
        window.app.document().markers().is_empty()
    });
    window.falls_asleep();
    assert!(!window.app.save.is_waiting(), "дело осталось незаконченным");
    assert_eq!(load_document(&own).unwrap().document.markers().len(), 2);
}

/// Диск под копиями. Проект сменился — и о копии, которую обещали сберечь, он думает, пока проверка не откроет ворота.
struct ThinksAfterParting {
    host: Host,
    former: ProjectTurn,
    gate: Gate,
}

impl Watches for ThinksAfterParting {
    fn before(&self, _: &Touch<'_>) -> io::Result<()> {
        if self.host.project_turn() != self.former {
            self.gate.pass();
        }
        Ok(())
    }
    fn after(&self, _: &Touch<'_>, _: Result<(), &io::Error>) -> io::Result<()> {
        Ok(())
    }
}

/// Ctrl+S над сохранённым проектом сперва заглядывает в файл, и заглядывает не окно. Что там чужое, оно узнаёт само. А выбрали чужую версию — так же само узнаёт, где осталась своя.
#[test]
fn a_look_into_the_file_and_a_copy_judged_at_last_wake_the_window() {
    let (folder, own) = (TempDir::new("asleep-look"), TempDir::new("asleep-look-own"));
    let path = folder.file("film.fcreator");
    let (app, places) = saved(&path, &own);
    std::fs::write(&path, foreign(5)).unwrap();
    let (host, gate) = (app.controller.host().clone(), Gate::default());
    let slow = ThinksAfterParting {
        former: host.project_turn(),
        host,
        gate: gate.clone(),
    };
    let _slow = watch(own.path(), Arc::new(slow));
    let mut window = Sleeper::with(app);
    window.falls_asleep();
    window.app.apply_file_choice(FileMenuChoice::Save);
    window.wakes_up_to("вопроса о чужом файле", |window| {
        window.app.save.stuck().is_some()
    });
    window.falls_asleep();
    window.app.answer_file_question(FileChoice::OpenTheirs);
    window.wakes_up_to("чужой версии", |window| {
        window.app.document().markers().len() == 5
    });
    gate.wait_for_work();
    window.falls_asleep();
    let asked = Instant::now();
    gate.open();
    window.wakes_up_to("слова о своей версии", |window| {
        let told = window.app.state.notice_detail().map(Path::new);
        told.is_some_and(|told| told.starts_with(own.path()))
    });
    // Слова о том, что проект открыт, гаснут через двенадцать секунд и тоже будят окно: такое пробуждение — не ответ.
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "о своей версии узнали случайно"
    );
    assert_eq!(markers_in(&places.untold(&[path])[0]), 2);
}

/// Диск под файлом замолчал, а человек просит сохранить. Молчит и диск, и рука — а окно всё равно узнаёт, что ждать нечего и где лежит работа.
#[test]
fn a_silent_disk_wakes_the_window() {
    let (folder, own) = (
        TempDir::new("asleep-silent"),
        TempDir::new("asleep-silent-own"),
    );
    let path = folder.file("film.fcreator");
    let (mut app, _disk, _) = silent_under((&path, &own), Some(SOON));
    edit_document(&mut app, 3.0);
    let mut window = Sleeper::with(app);
    window.app.apply_file_choice(FileMenuChoice::Save);
    window.wakes_up_to(
        "слов о молчащем диске и записи мимо него",
        |window| {
            window.app.controller.save_state() == SaveState::Saved && !window.app.save.is_waiting()
        },
    );
    assert_eq!(markers_in(&path), 3);
}
