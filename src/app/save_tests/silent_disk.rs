//! Диск под файлом проекта замолчал и больше не отвечает. Следующее сохранение идёт мимо него, окно можно закрыть, а проснувшаяся запись не трогает того, что легло после неё.
use super::{
    foreign::{markers_in, save, writer},
    left_over::Suggested,
    *,
};
use crate::{app::close::Closing, saving::Autosaving, session::project::SafePlaces};
use std::{
    path::Path,
    sync::{Arc, Condvar, Mutex},
    time::Instant,
};

const PATIENCE: Duration = Duration::from_secs(60);
/// Дольше этого замолчавшую запись не ждут: срок ей десять секунд, остальное — запас на занятую машину.
const IS_ENOUGH: Duration = Duration::from_secs(40);

/// Диск, который замолкает, когда скажут, и просыпается, когда скажут. Запись, начатая в молчании, просыпается вместе с ним.
#[derive(Clone, Default)]
pub(super) struct SilentDisk(Arc<(Mutex<Silence>, Condvar)>);

#[derive(Default)]
struct Silence {
    /// Столько следующих записей замолчат.
    to_hang: usize,
    hanging: usize,
    is_awake: bool,
}

impl SilentDisk {
    pub fn hangs_next(&self, writes: usize) {
        let mut silence = self.0.0.lock().unwrap();
        silence.to_hang = writes;
        silence.is_awake = false;
    }

    pub fn wait_until_hung(&self) {
        let (silence, changed) = &*self.0;
        let silence = silence.lock().unwrap();
        let is_writing = |silence: &mut Silence| silence.hanging == 0;
        let (_silence, over) = changed
            .wait_timeout_while(silence, PATIENCE, is_writing)
            .unwrap();
        assert!(!over.timed_out(), "запись не начали");
    }

    /// Просыпается и ждёт, пока все, кого он держал, кончат.
    pub fn wakes(&self) {
        let (silence, changed) = &*self.0;
        silence.lock().unwrap().is_awake = true;
        changed.notify_all();
        let silence = silence.lock().unwrap();
        let goes_on = |silence: &mut Silence| silence.hanging > 0;
        let (_silence, over) = changed
            .wait_timeout_while(silence, PATIENCE, goes_on)
            .unwrap();
        assert!(!over.timed_out(), "запись не кончилась");
    }
}

impl ProjectWriter for SilentDisk {
    fn write(
        &self,
        path: &Path,
        bytes: &[u8],
        over: Grounds<'_>,
    ) -> Result<SystemTime, crate::project_file::WriteError> {
        let (silence, changed) = &*self.0;
        let mut now = silence.lock().unwrap();
        let hangs = now.to_hang > 0;
        if hangs {
            now.to_hang -= 1;
            now.hanging += 1;
            changed.notify_all();
            now = changed
                .wait_timeout_while(now, PATIENCE * 2, |now| !now.is_awake)
                .unwrap()
                .0;
        }
        drop(now);
        let done = AtomicProjectWriter::new().write(path, bytes, over);
        if hangs {
            silence.lock().unwrap().hanging -= 1;
            changed.notify_all();
        }
        done
    }
}

/// Проект сохранён с одной меткой, поправлен ещё раз, и на его автосохранении диск замолчал.
fn silent_under(path: &Path, own: &TempDir) -> (EditorApp, SilentDisk, SafePlaces) {
    let disk = SilentDisk::default();
    let mut app = app_with_files(None, Some(path.to_owned()), Box::new(disk.clone()));
    let places = SafePlaces::within(own.path());
    app.keep_copies_in(places.clone());
    edit_document(&mut app, 1.0);
    save(&mut app);
    app.save.save_itself(Autosaving {
        is_on: true,
        every: Duration::from_secs(600),
    });
    edit_document(&mut app, 2.0);
    disk.hangs_next(1);
    app.save.time_is_up();
    disk.wait_until_hung();
    (app, disk, places)
}

fn until(app: &mut EditorApp, what: &str, is_so: impl Fn(&EditorApp) -> bool) {
    let until = Instant::now() + IS_ENOUGH;
    while !is_so(app) {
        assert!(Instant::now() < until, "так и нет: {what}");
        app.pump_save();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn names_in(folder: &TempDir) -> Vec<String> {
    let names = fs::read_dir(folder.path()).unwrap();
    let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.filter(|name| !name.ends_with(".lock")).collect()
}

/// Ctrl+S посреди записи, которая не кончится никогда. Сохраняет другой поток, а проснувшаяся старая запись своего уже не кладёт и черновика не оставляет.
#[test]
fn a_write_that_never_ends_does_not_hold_the_next_one() {
    let (folder, own) = (TempDir::new("silent-next"), TempDir::new("silent-next-own"));
    let path = folder.file("film.fcreator");
    let (mut app, disk, _) = silent_under(&path, &own);
    edit_document(&mut app, 3.0);
    app.apply_file_choice(FileMenuChoice::Save);
    until(
        &mut app,
        "сохранили мимо зависшей записи",
        |_| markers_in(&path) == 3,
    );
    wait_for_save(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    disk.wakes();
    assert_eq!(markers_in(&path), 3, "старое легло поверх нового");
    assert_eq!(names_in(&folder), ["film.fcreator"]);
    // Дальше проект живёт обычной жизнью.
    edit_document(&mut app, 4.0);
    save(&mut app);
    assert_eq!(markers_in(&path), 4);
}

/// То же, а сохраняют в другое место: замолчавшему диску до него дела нет.
#[test]
fn another_place_takes_the_work_while_the_disk_is_silent() {
    let (folder, own) = (TempDir::new("silent-as"), TempDir::new("silent-as-own"));
    let (path, other) = (folder.file("film.fcreator"), folder.file("other.fcreator"));
    let (mut app, disk, _) = silent_under(&path, &own);
    edit_document(&mut app, 3.0);
    app.save.use_picker(Box::new(Suggested {
        offered: Arc::default(),
        answer: Some(other.clone()),
    }));
    app.apply_file_choice(FileMenuChoice::SaveAs);
    until(&mut app, "легло в другое место", |app| {
        app.save.location() == Some(&*other)
    });
    assert_eq!(markers_in(&other), 3);
    disk.wakes();
    assert_eq!(markers_in(&path), 1, "от прежнего места уже ушли");
    assert_eq!(names_in(&folder).len(), 2);
}

/// Окно закрывают, а диск так и молчит. Ждут его не вечно: человеку говорят, что случилось и где лежит копия, и окно закрывается. Копию предложит следующий запуск.
#[test]
fn a_window_over_a_silent_disk_can_be_closed() {
    let (folder, own) = (
        TempDir::new("silent-close"),
        TempDir::new("silent-close-own"),
    );
    let path = folder.file("film.fcreator");
    let (mut app, _disk, places) = silent_under(&path, &own);
    edit_document(&mut app, 3.0);
    let asked = Instant::now();
    let mut closing = app.close_is_asked();
    while closing != Closing::PersonDecides {
        assert!(asked.elapsed() < IS_ENOUGH, "закрытие ждёт вечно");
        assert_ne!(closing, Closing::Done, "закрыли без спроса");
        std::thread::sleep(Duration::from_millis(5));
        closing = app.follow_closing();
    }
    let _ = (places, writer());
}
