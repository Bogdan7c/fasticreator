//! Просьба говорит о проекте, который был открыт, когда её дали. Пока её исполняют, человек успевает поправить его или открыть другой.
use super::*;
use std::{fs, io::Write as _, os::unix::fs::OpenOptionsExt as _, time::Instant};

/// Файл, который не дочитать, пока не разрешат: на его месте именованный канал.
struct SlowFile {
    path: PathBuf,
    inside: Vec<u8>,
}

impl SlowFile {
    fn at(path: PathBuf, inside: Vec<u8>) -> Self {
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.unwrap().success());
        Self { path, inside }
    }

    /// Ждёт, пока файл начнут читать, и делает `meanwhile`. Потом даёт его дочитать. Дальше на этом месте обычный файл.
    fn while_it_is_read(&self, meanwhile: impl FnOnce()) {
        let until = Instant::now() + PATIENCE;
        let mut pipe = loop {
            // Читателя нет — не ждать, а сказать об этом.
            let no_wait = rustix::fs::OFlags::NONBLOCK.bits().cast_signed();
            let opened = fs::File::options()
                .write(true)
                .custom_flags(no_wait)
                .open(&self.path);
            match opened {
                Ok(pipe) => break pipe,
                Err(_) => assert!(Instant::now() < until, "читать так и не начали"),
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        rustix::fs::fcntl_setfl(&pipe, rustix::fs::OFlags::empty()).unwrap();
        meanwhile();
        let usual = self.path.with_extension("usual");
        fs::write(&usual, &self.inside).unwrap();
        fs::rename(&usual, &self.path).unwrap();
        pipe.write_all(&self.inside).unwrap();
    }
}

impl Desk {
    /// Человек расстаётся с нынешним проектом и начинает новый.
    pub(super) fn person_starts_anew(&self) {
        let next = Next::New(Box::new(Project::new(ProjectSettings::default())));
        self.home
            .replace(&self.host, next, self.host.parting_with_all())
            .unwrap();
    }
}

/// «Записать туда, заменив, что лежит» разрешили этому проекту. Другой, который открыли, пока смотрели, что там лежит, туда не ложится.
#[test]
fn a_late_save_as_does_not_write_another_project() {
    let desk = Desk::of_service();
    desk.mark(1.0);
    let theirs = b"someone's work".to_vec();
    let film = SlowFile::at(desk.file("film.fcreator"), theirs.clone());
    let replace = json!({ "path": film.path, "if_exists": "replace" });
    let reason = std::thread::scope(|scope| {
        let asking = scope.spawn(|| desk.refused(SAVE_AS, replace));
        film.while_it_is_read(|| desk.person_starts_anew());
        asking.join().unwrap()
    });
    assert_eq!(reason, reasons::PROJECT_REPLACED);
    assert_eq!(fs::read(&film.path).unwrap(), theirs);
    assert_eq!(desk.home.path(), None);
    assert_eq!(desk.host.file_state(), FileState::NeverSaved);
}

/// `unsaved: discard` — согласие потерять то, что видели. Пока файл читали, человек сделал ещё что-то: этого не бросают.
#[test]
fn a_late_open_does_not_discard_what_was_done_since() {
    // Что человек успел и чем это кончилось.
    type Meanwhile = fn(&Desk);
    let cases: [(Meanwhile, Option<&str>); 4] = [
        (|_| {}, None),
        (|desk| desk.mark(7.0), Some(reasons::PROJECT_UNSAVED)),
        (
            |desk| {
                desk.person_starts_anew();
                desk.mark(7.0);
            },
            Some(reasons::PROJECT_REPLACED),
        ),
        // Терять нечего, а просьба всё равно не об этом проекте.
        (Desk::person_starts_anew, Some(reasons::PROJECT_REPLACED)),
    ];
    for (case, (meanwhile, wanted)) in cases.into_iter().enumerate() {
        let desk = Desk::of_service();
        let ready = desk.file("ready.fcreator");
        desk.act(SAVE_AS, json!({ "path": ready })).unwrap();
        let film = SlowFile::at(desk.file("film.fcreator"), fs::read(&ready).unwrap());
        desk.mark(1.0);
        let left = Mutex::new(0);
        let seen = desk.work();
        let done = std::thread::scope(|scope| {
            let open = json!({ "path": film.path, "unsaved": "discard", "work": seen });
            let asking = scope.spawn(|| desk.act(OPEN, open));
            film.while_it_is_read(|| {
                meanwhile(&desk);
                *left.lock().unwrap() = desk.markers();
            });
            asking.join().unwrap()
        });
        let reason = done.err().and_then(|refusal| refusal.reason);
        assert_eq!(reason.as_deref(), wanted, "случай {case}");
        if wanted.is_some() {
            assert_eq!(desk.markers(), *left.lock().unwrap(), "случай {case}");
            assert_ne!(desk.home.path().as_ref(), Some(&film.path));
        }
    }
}

/// Просьба открыть другой проект ждала окна, а человек тем временем правил. Окно спрашивает о том же, о чём просили, и работа цела.
#[test]
fn an_errand_that_waited_for_the_window_keeps_its_consent() {
    let errands = Arc::<Errands>::default();
    let (woken, wakes) = std::sync::mpsc::channel();
    errands.wake_by(move || {
        let _ = woken.send(());
    });
    let desk = Desk::with(ProjectHome::default(), errands.clone());
    desk.mark(1.0);
    for is_edited in [true, false] {
        let marks = std::thread::scope(|scope| {
            let discard = json!({ "unsaved": "discard", "work": desk.work() });
            let asking = scope.spawn(|| desk.act(NEW, discard));
            wakes.recv_timeout(PATIENCE).unwrap();
            if is_edited {
                desk.mark(7.0);
            }
            let marks = desk.markers();
            let Errand { wish, answer } = errands.take().unwrap();
            let Wish::Project { next, parting } = wish else {
                panic!("просили о проекте, а не об окне");
            };
            answer.give(desk.home.replace(&desk.host, next, parting));
            let reason = asking.join().unwrap().err();
            let reason = reason.and_then(|refusal| refusal.reason);
            let wanted = is_edited.then_some(reasons::PROJECT_UNSAVED);
            assert_eq!(reason.as_deref(), wanted);
            marks
        });
        assert_eq!(desk.markers(), if is_edited { marks } else { 0 });
    }
}

/// Служба, которая в первый раз отвечает «занято», а пока клиент повторяет, человек успевает поправить проект.
struct BusyOnce {
    next: Arc<ReplacesItself>,
    asked: AtomicBool,
}

impl ReplacesProject for BusyOnce {
    fn replace(&self, next: Next, parting: kernel::Parting) -> Result<(), Refusal> {
        if !self.asked.swap(true, Ordering::SeqCst) {
            return Err(Refusal::new(RefusalCode::Busy));
        }
        self.next.replace(next, parting)
    }
}

/// Согласие называет версию, которую программа видела. Пока она решала — или пока просьба ждала повтора после «занято», —
/// поправили другие: этого не бросают, а отказ называет новую версию. Без версии согласия нет вовсе.
#[test]
fn consent_to_discard_is_about_the_work_the_program_saw() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.mark(1.0);
    let seen = desk.work();
    desk.mark(2.0);
    let (marks, now) = (desk.markers(), desk.work());
    for (action, input) in [
        (NEW, json!({ "unsaved": "discard", "work": seen })),
        (
            OPEN,
            json!({ "path": film, "unsaved": "discard", "work": seen }),
        ),
        (NEW, json!({ "unsaved": "discard" })),
    ] {
        let refusal = desk.act(action, input).unwrap_err();
        assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_UNSAVED));
        assert_eq!(refusal.details.get("work"), Some(&json!(now)), "{action}");
        assert_eq!(desk.markers(), marks, "{action}");
    }
    desk.act(NEW, json!({ "unsaved": "discard", "work": now }))
        .unwrap();
    assert_eq!(desk.markers(), 0);
}

#[test]
fn a_retry_after_busy_carries_the_same_consent() {
    let home = ProjectHome::default();
    let itself = Arc::new(ReplacesItself::new(home.clone()));
    let busy = BusyOnce {
        next: Arc::clone(&itself),
        asked: AtomicBool::new(false),
    };
    let desk = Desk::with(home, Arc::new(busy));
    itself.serve(&desk.host);
    desk.mark(1.0);
    let discard = json!({ "unsaved": "discard", "work": desk.work() });

    let first = desk.act(NEW, discard.clone()).unwrap_err();
    assert_eq!(first.code, RefusalCode::Busy);
    desk.mark(2.0);
    let marks = desk.markers();
    let again = desk.act(NEW, discard).unwrap_err();

    assert_eq!(again.reason.as_deref(), Some(reasons::PROJECT_UNSAVED));
    assert_eq!(desk.markers(), marks);
}

/// Записать, записать в другой файл, открыть, начать новый: просьба, которую дали в прежнем проекте, в следующем не делает ничего.
#[test]
fn a_request_of_the_former_project_does_nothing_in_the_next() {
    let desk = Desk::of_service();
    let replaces = Arc::new(ReplacesItself::new(desk.home.clone()));
    replaces.serve(&desk.host);
    let actions = ProjectActions::new(desk.home.clone(), replaces);
    actions.serve(&desk.host);
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    let parting = desk.host.parting_with_all();
    let asked = Asked {
        frozen: Vec::new(),
        remembered: None,
        client: desk.guest.client(),
        operation: OperationId::new("late").unwrap(),
        project: parting.project,
        variant: protocol::VariantId::MAIN,
        files: Vec::new(),
        rights: Vec::new(),
        jobs_at_most: 1,
    };
    desk.person_starts_anew();
    // У нового проекта файла ещё нет, а ответ всё равно о том, что проект другой.
    let refusal = actions.perform(&asked, SAVE, &json!({})).unwrap_err();
    assert_eq!(
        refusal.reason.as_deref(),
        Some(reasons::PROJECT_REPLACED),
        "{refusal:?}"
    );
    let next = desk.file("next.fcreator");
    desk.act(SAVE_AS, json!({ "path": next })).unwrap();
    let marks = desk.markers();
    desk.mark(1.0);
    for (action, input) in [
        (SAVE, json!({})),
        (NEW, json!({})),
        (NEW, json!({ "unsaved": "discard" })),
    ] {
        let refusal = actions.perform(&asked, action, &input).unwrap_err();
        let reason = refusal.reason.as_deref();
        // Незаписанное видно и до самой замены.
        let is_known = reason == Some(reasons::PROJECT_REPLACED)
            || (action == NEW && reason == Some(reasons::PROJECT_UNSAVED));
        assert!(is_known, "{action}: {refusal:?}");
        assert_eq!(desk.markers(), marks + 1);
        assert_eq!(markers_in(&next), marks);
    }
}

/// Место для записи сличают с диском без замка, и проект меняют как раз в это время. Пишут либо тот, о котором просили, либо никакой.
#[test]
fn a_project_that_came_while_the_place_was_looked_at_is_not_written() {
    let desk = Desk::of_service();
    // Чем длиннее путь, тем дольше его раскрывают: нового проекта хватает, чтобы успеть.
    let around = "../allowed/".repeat(300);
    let path = desk.file(&format!("{around}film.fcreator"));
    let (mut written, mut refused) = (0, 0);
    let until = Instant::now() + PATIENCE;
    for round in 0_u64.. {
        desk.person_starts_anew();
        desk.mark(1.0);
        let about = desk.host.project_turn();
        let is_begun = AtomicBool::new(false);
        let saving = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !is_begun.load(Ordering::Acquire) {
                    std::hint::spin_loop();
                }
                // Каждый раз чуть позже: раньше взгляда на диск, посреди него и после.
                std::thread::sleep(Duration::from_micros(round * 5));
                desk.person_starts_anew();
            });
            is_begun.store(true, Ordering::Release);
            let to = Destination::FreeFile(&path);
            desk.home
                .begin_save(&desk.host, to, about, None, Cause::kernel())
        });
        match saving {
            Ok(saving) => {
                written += 1;
                let saving::What::Project { begin, .. } = &saving.what else {
                    panic!("пишут проект");
                };
                assert_eq!(begin.snapshot.markers().len(), 1, "круг {round}");
            }
            Err(why) => {
                refused += 1;
                assert_eq!(why, NotBegun::Replaced);
            }
        }
        // На занятой машине один из двух исходов приходится ждать дольше.
        if round >= 200 && written > 0 && refused > 0 {
            return;
        }
        assert!(Instant::now() < until, "{written} и {refused}");
    }
}
