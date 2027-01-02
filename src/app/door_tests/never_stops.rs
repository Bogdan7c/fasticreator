//! Чужая программа правит проект без остановки, а человек с ним расстаётся.
use super::*;
use crate::{
    project_file::{Grounds, ProjectWriter, WriteError, load_document},
    ui::file_menu::FileMenuChoice,
};
use std::{
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::SystemTime,
};

/// Правит без остановки, пока с ним говорят, но не дольше `until`, и отвечает, сколько правок подтвердили.
fn mark_without_a_pause(client: &Client, is_going: &AtomicBool, until: Instant) -> usize {
    let mut confirmed = 0;
    for number in (1..).take_while(|_| Instant::now() < until) {
        match mark(client, &format!("{number}s")) {
            Ok(_) => {
                confirmed += 1;
                is_going.store(true, Ordering::Release);
            }
            Err(error) if error.reason() == Some(reasons::WINDOW_BUSY) => {}
            Err(_) => break,
        }
    }
    confirmed
}

/// Пишет верно, но не быстро.
struct SlowWriter(Arc<AtomicUsize>);

impl ProjectWriter for SlowWriter {
    fn write(
        &self,
        path: &Path,
        bytes: &[u8],
        over: Grounds<'_>,
    ) -> Result<SystemTime, WriteError> {
        self.0.fetch_add(1, Ordering::AcqRel);
        std::thread::sleep(Duration::from_millis(150));
        AtomicProjectWriter::new().write(path, bytes, over)
    }
}

/// Чужая программа правит без остановки, а человек закрывает окно или начинает новый проект: записью или отказом от правок. Окно с этим
/// справляется, а не пишет и не спрашивает без конца, и записанное — всё, на что программе ответили «готово».
#[test]
fn a_program_that_never_stops_editing_does_not_hold_the_closing_window() {
    use PendingIntent::{CloseWindow, NewProject};
    for (saves_itself, choice, intent) in [
        (true, UnsavedChoice::Save, CloseWindow),
        (false, UnsavedChoice::Save, CloseWindow),
        (false, UnsavedChoice::Discard, CloseWindow),
        (false, UnsavedChoice::Discard, NewProject),
    ] {
        let mut bench = Bench::new();
        let helper = bench.helper();
        let film = bench.saves_as(&helper, "Film.fcreator");
        let writes = Arc::<AtomicUsize>::default();
        let app = bench.window.app();
        let picker = SlowPicker {
            chosen: None,
            meanwhile: Arc::default(),
        };
        app.attach_save_flow(Box::new(SlowWriter(writes.clone())), Box::new(picker));
        if saves_itself {
            app.apply_file_choice(FileMenuChoice::ToggleAutosave);
        }
        let is_going = AtomicBool::new(false);
        let until = Instant::now() + PATIENCE;
        let confirmed = std::thread::scope(|scope| {
            let editing = scope.spawn(|| mark_without_a_pause(&helper, &is_going, until));
            while !is_going.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            bench.window.harness.step();
            let is_over = |app: &EditorApp| match intent {
                CloseWindow => app.close == CloseState::Complete,
                _ => !app.save.has_file(),
            };
            match intent {
                CloseWindow => bench.window.app().request_close(),
                _ => bench.window.app().apply_file_choice(FileMenuChoice::New),
            }
            let mut answers = 0;
            while !is_over(bench.window.app()) {
                assert!(Instant::now() < until, "{intent:?}: конца так и нет");
                let app = bench.window.app();
                if app.save.question().is_some() {
                    // Человек отвечает не сразу, и программа за это время правит дальше.
                    std::thread::sleep(Duration::from_millis(20));
                    answer(app, choice);
                    answers += 1;
                    if choice == UnsavedChoice::Save {
                        // Эта правка в начатую запись уже не попала бы.
                        let refused = mark(&helper, "0s").unwrap_err();
                        assert_eq!(refused.reason(), Some(reasons::WINDOW_BUSY));
                    }
                }
                bench.window.harness.step();
            }
            assert!(answers <= 2, "спросили {answers} раз");
            assert_eq!(answers == 0, saves_itself);
            helper.close();
            editing.join().unwrap()
        });
        let in_file = load_document(&film).unwrap().document.markers().len();
        if choice == UnsavedChoice::Save {
            let writes = writes.load(Ordering::Acquire);
            // Рядом могла идти запись самого автосохранения.
            let most = if saves_itself { 2 } else { 1 };
            assert!(writes <= most, "писали {writes} раз");
            assert_eq!(in_file, confirmed);
        } else {
            assert_eq!(in_file, 0);
        }
    }
}

/// На диске нет места.
struct FullDisk;

impl ProjectWriter for FullDisk {
    fn write(&self, path: &Path, _: &[u8], _: Grounds<'_>) -> Result<SystemTime, WriteError> {
        Err(WriteError::Write {
            path: path.to_owned(),
            kind: std::io::ErrorKind::StorageFull,
        })
    }
}

/// Ждать программе велят, только пока решается, что будет с проектом. Записать не вышло, и висит вопрос — она правит этот, открыли другой —
/// тот. Отказ от прежних правок к следующему вопросу не относится.
#[test]
fn a_program_is_let_in_again_when_the_parting_is_over() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    bench.saves_as(&helper, "Film.fcreator");
    let app = bench.window.app();
    let picker = SlowPicker {
        chosen: None,
        meanwhile: Arc::default(),
    };
    app.attach_save_flow(Box::new(FullDisk), Box::new(picker));
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    mark_by_hand(app, 1.0);
    app.request_close();
    let until = Instant::now() + PATIENCE;
    while bench.window.app().save.question().is_none() {
        assert!(Instant::now() < until, "о неудачной записи не спросили");
        bench.window.harness.step();
    }
    mark(&helper, "2s").unwrap();
    answer(bench.window.app(), UnsavedChoice::Cancel);
    bench.window.settle();

    // Дважды отказались от правок, а другого проекта так и нет: файл не выбрали, а выбранный не прочитался.
    let missing = bench.folder.file("missing.fcreator");
    let mut free_seconds = 3..;
    let mut mark_somewhere = || {
        let at = format!("{}s", free_seconds.next().unwrap());
        mark(&helper, &at).unwrap();
    };
    for wish in [
        FileMenuChoice::Open,
        FileMenuChoice::OpenRecent(missing),
        FileMenuChoice::New,
        FileMenuChoice::New,
    ] {
        let is_new = wish == FileMenuChoice::New;
        bench.window.app().apply_file_choice(wish);
        while bench.window.app().save.question().is_none() {
            assert!(Instant::now() < until, "о правках не спросили");
            bench.window.harness.step();
        }
        mark_somewhere();
        bench.window.settle();
        answer(bench.window.app(), UnsavedChoice::Discard);
        bench.window.app().wait_for_opening();
        bench.window.settle();
        assert_eq!(bench.markers() == 0, is_new);
        mark_somewhere();
        bench.window.settle();
    }
}
