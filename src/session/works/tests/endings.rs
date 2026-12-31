//! Концы работ: готовый файл встаёт на место, а ответы попадают в документ, только пока их ждут. Останавливают каждую ровно в опасном месте.
use super::*;
use std::path::PathBuf;

/// Папка, куда пишет [`Filing`], и книга черновиков рядом с ней.
struct Place(TempDir);

impl Place {
    fn new(name: &str) -> Self {
        let own = Self(TempDir::new(name));
        std::fs::create_dir_all(own.folder()).unwrap();
        own
    }

    fn folder(&self) -> PathBuf {
        self.0.file("out")
    }

    /// Книга, какой её откроет новый запуск.
    fn book(&self) -> DraftBook {
        DraftBook::at(self.0.file("book"))
    }

    fn bench(&self) -> Bench {
        self.bench_of(|_| ())
    }

    fn bench_of(&self, change: impl FnOnce(&mut ClientSettings)) -> Bench {
        let mut limits = ClientSettings::default();
        change(&mut limits);
        Bench::within(limits, |tools| tools.drafts = self.book())
    }

    /// Просьба написать файл. `more` — что ещё в ней сказано.
    fn input(&self, more: &[&str]) -> Value {
        let mut input = json!({ "place": self.folder().join("film") });
        for name in more {
            input[*name] = json!(true);
        }
        input
    }

    fn piece(&self, number: u64) -> PathBuf {
        self.folder().join(format!("film.{number}.dat"))
    }

    /// Всё, что лежит в папке: и готовое, и забытые черновики.
    fn files(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.folder()).unwrap();
        let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<String> = names.collect();
        names.sort();
        names
    }

    fn wait_until_empty(&self) {
        let deadline = Instant::now() + PATIENCE;
        while !self.files().is_empty() {
            assert!(Instant::now() < deadline, "так и лежит: {:?}", self.files());
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Терпения у ряда на одну секунду.
fn impatient(limits: &mut ClientSettings) {
    limits.stuck_seconds = 1;
}

type Deed = fn(&Bench, JobId);

/// Что может случиться с работой, пока её готовое ещё не приняли, и чем она тогда кончится. `None` — ничем: ей это не мешает.
fn deeds() -> [(Deed, Option<JobState>); 4] {
    let cancel: Deed = |bench, job| {
        let session = bench.host.session();
        session.cancel_job(bench.owner, job).unwrap();
    };
    let turns_down: Deed = |bench, _| bench.turns_down();
    let opens: Deed = |bench, _| drop(bench.host.open(Opened::new(spoken_film().0)).unwrap());
    let marks: Deed = |bench, _| bench.person(EditorCommand::AddMarker { at: Time::ZERO });
    [
        (cancel, Some(JobState::Cancelled)),
        (turns_down, Some(JobState::Outdated)),
        (opens, Some(JobState::Outdated)),
        (marks, None),
    ]
}

/// Файл готов, но ещё не на месте. Дождались — он встаёт; отменили, вход стал другим, открыли другой проект — от него не остаётся и черновика.
#[test]
fn a_file_takes_its_place_only_while_it_is_wanted() {
    for (case, (deed, expected)) in deeds().into_iter().enumerate() {
        let place = Place::new(&format!("wanted-{case}"));
        let bench = place.bench();
        let job = bench.orders(bench.owner, "file.write", place.input(&[]));
        bench.ready.wait_for_work();
        assert_eq!(place.files().len(), 1, "черновик лежит рядом с местом");
        assert!(!place.piece(1).exists());
        deed(&bench, job);
        bench.ready.open();
        let state = bench.ended(job);
        match expected {
            Some(expected) => {
                assert_eq!(state, expected, "случай {case}");
                bench.quiet("file.write");
                assert!(place.files().is_empty(), "{:?}", place.files());
            }
            None => {
                let JobState::Done { result } = state else {
                    panic!("файл не встал: {state:?}");
                };
                assert_eq!(result.unwrap()["pieces"], 1);
                assert_eq!(place.files(), ["film.1.dat"]);
                assert_eq!(std::fs::read(place.piece(1)).unwrap(), b"piece 1");
            }
        }
    }
}

/// Остановиться велели, пока файл вставал на место. Просьбу приняли: этот файл остаётся, а остального не будет. Нечему было оставаться — работа сделана.
#[test]
fn a_stop_on_the_way_spares_only_what_is_already_placed() {
    for (pieces, ends) in [(1, None), (3, Some(JobState::Cancelled))] {
        let place = Place::new(&format!("on-its-way-{pieces}"));
        let bench = place.bench();
        let mut input = place.input(&["is_slow"]);
        input["pieces"] = json!(pieces);
        let job = bench.orders(bench.owner, "file.write", input);
        bench.ready.open();
        bench.moves.wait_for_work();
        let state = bench.job(job).state;
        assert!(matches!(state, JobState::Publishing { .. }), "{state:?}");
        let session = bench.host.session();
        session.cancel_job(bench.owner, job).unwrap();
        assert_eq!(bench.job(job).state, JobState::Stopping);
        bench.moves.open();
        let state = bench.ended(job);
        match ends {
            Some(ends) => assert_eq!(state, ends),
            None => assert!(matches!(state, JobState::Done { .. }), "{state:?}"),
        }
        bench.quiet("file.write");
        assert_eq!(place.files(), ["film.1.dat"], "кусков просили {pieces}");
    }
}

/// Куски, которые встали на место раньше, остаются, когда отменили остальное.
#[test]
fn pieces_already_placed_stay() {
    let place = Place::new("pieces");
    let bench = place.bench();
    let mut input = place.input(&[]);
    input["pieces"] = json!(3);
    let job = bench.orders(bench.owner, "file.write", input);
    bench.ready.wait_for_work();
    let session = bench.host.session();
    session.cancel_job(bench.owner, job).unwrap();
    bench.ready.open();
    assert_eq!(bench.ended(job), JobState::Cancelled);
    bench.quiet("file.write");
    assert_eq!(place.files(), ["film.1.dat", "film.2.dat"]);
}

/// Файл и правка о нём — один конец. Файл уже на месте, а правку ещё не взяли: человек расстаётся с проектом. Взяли — остаются оба; отменили, вход стал
/// другим или проект — нет ни правки, ни файла.
#[test]
fn a_file_and_its_edit_have_one_end() {
    for (case, (deed, expected)) in deeds().into_iter().enumerate() {
        let place = Place::new(&format!("one-end-{case}"));
        let bench = place.bench();
        let path_of = |bench: &Bench| {
            let document = bench.document();
            let source = document.media_source(bench.media).unwrap();
            source.asset_path().unwrap().to_owned()
        };
        let before = path_of(&bench);
        bench.host.refuse_edits(NoEdits::Parting);
        let job = bench.orders(bench.owner, "file.write", place.input(&["relinks"]));
        bench.ready.open();
        // Поток взялся за следующую — значит, готовое уже отложил.
        let listening = bench.orders(bench.owner, "sound.listen", json!({}));
        bench.wait(listening, "отложили", is_running);
        assert_eq!(place.files(), ["film.1.dat"]);
        assert!(is_running(&bench.job(job).state), "передумать ещё можно");
        // Правит человек, а не служба: ему прощание с проектом не помеха.
        deed(&bench, job);
        bench.host.accept_edits(NoEdits::Parting);
        let state = bench.ended(job);
        let Some(expected) = expected else {
            assert!(matches!(state, JobState::Done { .. }), "{state:?}");
            assert_eq!(place.files(), ["film.1.dat"]);
            assert_eq!(PathBuf::from(path_of(&bench)), place.piece(1));
            continue;
        };
        assert_eq!(state, expected, "случай {case}");
        place.wait_until_empty();
        assert_eq!(path_of(&bench), before, "случай {case}");
    }
}

/// На месте уже лежит чужой файл. Его не заменяют: работа кончается отказом, а он цел. А то же содержимое под именем по содержимому — это тот же файл, и
/// двух не бывает.
#[test]
fn what_lies_there_already_is_never_replaced() {
    let place = Place::new("taken");
    let bench = place.bench();
    std::fs::write(place.piece(1), b"mine").unwrap();
    bench.ready.open();
    let job = bench.orders(bench.owner, "file.write", place.input(&["relinks"]));
    let before = bench.document();
    assert_eq!(why(&bench.ended(job)), reasons::PLACE_TAKEN);
    assert_eq!(std::fs::read(place.piece(1)).unwrap(), b"mine");
    assert_eq!(place.files(), ["film.1.dat"]);
    assert_eq!(bench.document(), before);

    let place = Place::new("by-content");
    let bench = place.bench();
    bench.ready.open();
    let input = place.input(&["by_content"]);
    let first = bench.orders(bench.owner, "file.write", input.clone());
    assert!(matches!(bench.ended(first), JobState::Done { .. }));
    let files = place.files();
    assert_eq!(files.len(), 1);
    assert!(files[0].len() > 64, "{files:?}");
    let second = bench.orders(bench.owner, "file.write", input);
    assert!(matches!(bench.ended(second), JobState::Done { .. }));
    assert_eq!(place.files(), files);
    assert_eq!(
        std::fs::read(place.folder().join(&files[0])).unwrap(),
        b"piece 1"
    );
}

/// Программа упала, когда файл уже стоял на месте, а правку ещё не приняли. Уборка его не трогает, а повтор того же заказа берёт готовым. Файл с тех пор
/// изменили — это уже не он.
#[test]
fn a_file_of_a_crashed_run_is_taken_ready() {
    for is_changed in [false, true] {
        let place = Place::new(&format!("crashed-{is_changed}"));
        let made_for = format!("{} 1", place.folder().join("film").display());
        let draft = place
            .book()
            .draft(drafts::Place::Exactly(place.piece(1)), &made_for);
        let draft = draft.unwrap();
        std::fs::write(draft.path(), b"piece 1").unwrap();
        let placed = drafts::Draft::publish(Box::new(draft.seal().unwrap())).unwrap();
        // Так падает программа: ничего за собой не убрав.
        std::mem::forget(placed);
        if is_changed {
            std::fs::write(place.piece(1), b"changed by hand").unwrap();
        }
        let bench = place.bench();
        bench.ready.open();
        let job = bench.orders(bench.owner, "file.write", place.input(&["relinks"]));
        let state = bench.ended(job);
        let written = bench.written.load(Ordering::SeqCst);
        if is_changed {
            assert_eq!(why(&state), reasons::PLACE_TAKEN);
            assert_eq!(std::fs::read(place.piece(1)).unwrap(), b"changed by hand");
            continue;
        }
        assert!(matches!(state, JobState::Done { .. }), "{state:?}");
        assert_eq!(written, 0, "сделанное делали второй раз");
        assert!(
            place.book().made_before(&made_for).is_none(),
            "его уже приняли"
        );
        assert_eq!(place.files(), ["film.1.dat"]);
    }
}

/// Черновики упавшего запуска убирают при следующем. Живого запуска не трогают, и чужого файла тоже, что бы ни говорила пометка.
#[test]
fn drafts_of_a_crashed_run_are_swept() {
    let place = Place::new("swept");
    let book = place.0.file("book");
    let crashed = book.join("1-1-0");
    std::fs::create_dir_all(&crashed).unwrap();
    std::fs::write(crashed.join("lock"), b"").unwrap();
    let left = place.folder().join(".fasticreator-draft-1-0.dat");
    std::fs::write(&left, b"half").unwrap();
    std::fs::write(crashed.join("0"), left.to_str().unwrap()).unwrap();
    let film = place.folder().join("film.mp4");
    std::fs::write(&film, b"mine").unwrap();
    std::fs::write(crashed.join("1"), film.to_str().unwrap()).unwrap();
    let alive = place.book();
    let held = alive.draft(drafts::Place::Exactly(place.piece(7)), "alive");
    let held = held.unwrap();

    let _bench = place.bench();
    let deadline = Instant::now() + PATIENCE;
    while crashed.exists() {
        assert!(
            Instant::now() < deadline,
            "страница упавшего запуска осталась"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!left.exists());
    assert!(film.exists(), "чужое стёрли по испорченной пометке");
    assert!(held.path().exists(), "живому запуску помешали");
    drop((held, alive));
    assert_eq!(place.files(), ["film.mp4"]);
}

/// Из двух файлов встал один. Половины не бывает: убирают и его.
#[test]
fn half_of_the_files_is_not_left() {
    let place = Place::new("half");
    let book = place.book();
    let ready = |number: u64| -> Box<dyn drafts::Draft> {
        let draft = book.draft(drafts::Place::Exactly(place.piece(number)), "half");
        Box::new(draft.unwrap().seal().unwrap())
    };
    let both = vec![ready(1), ready(2)];
    std::fs::write(place.piece(2), b"mine").unwrap();
    let placed = drafts::publish(both, || Ok(()));
    let Err(kernel::NotPublished::Refused(refusal)) = placed else {
        panic!("место было занято");
    };
    assert_eq!(reason(&refusal), reasons::PLACE_TAKEN);
    assert_eq!(place.files(), ["film.2.dat"]);
}

/// Работу перестали ждать, а поток очнулся с готовым файлом. Ставить его на место он уже не вправе.
#[test]
fn an_abandoned_thread_publishes_nothing() {
    let place = Place::new("abandoned");
    let bench = place.bench_of(impatient);
    let job = bench.orders(bench.owner, "file.write", place.input(&[]));
    bench.ready.wait_for_work();
    let session = bench.host.session();
    session.cancel_job(bench.owner, job).unwrap();
    assert_eq!(bench.ended(job), JobState::Cancelled);
    assert_eq!(place.files().len(), 1, "поток ещё держит черновик");
    bench.ready.open();
    let deadline = Instant::now() + PATIENCE;
    while !place.files().is_empty() {
        assert!(!place.piece(1).exists(), "брошенный поток поставил файл");
        assert!(Instant::now() < deadline, "черновик так и лежит");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Диск завис на самом переезде. Ряд его не ждёт: чем кончилось, честно неизвестно, а следующую работу делает новый поток. Долгая череда коротких
/// переездов зависанием не считается.
#[test]
fn a_publication_that_hangs_does_not_hold_the_row() {
    let place = Place::new("hangs");
    let bench = place.bench_of(impatient);
    let input = place.input(&["is_slow"]);
    let job = bench.orders(bench.owner, "file.write", input);
    bench.ready.wait_for_work();
    // Следующую заказали раньше: о переезде смотрителю больше никто, кроме ядра, не скажет.
    let listening = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.ready.open();
    bench.moves.wait_for_work();
    let JobState::Failed { refusal } = bench.ended(job) else {
        panic!("переезд не кончался");
    };
    assert_eq!(refusal.code, RefusalCode::OutcomeUnknown);
    bench.wait(listening, "следующая", is_running);
    bench.moves.open();
}

/// Папку для файла не завести: работа кончается причиной, и путей в ней нет.
#[test]
fn a_file_that_can_not_be_written_is_an_honest_refusal() {
    let place = Place::new("not-written");
    std::fs::write(place.folder().join("flat"), b"not a folder").unwrap();
    let bench = place.bench();
    let input = json!({ "place": place.folder().join("flat").join("film") });
    let job = bench.orders(bench.owner, "file.write", input);
    let state = bench.ended(job);
    assert_eq!(why(&state), reasons::RESULT_NOT_STORED);
    assert!(!format!("{state:?}").contains("flat"), "{state:?}");
}

/// Ответы для всех служб документ узнаёт вместе с концом работы. Вход стал другим или передумали — не узнаёт ничего.
#[test]
fn answers_reach_the_document_only_while_they_are_wanted() {
    for (deed, expected) in deeds() {
        let bench = Bench::new();
        let file = bench.document().media_sources()[0].content_key();
        let job = bench.orders(bench.owner, "sound.hear", json!({}));
        bench.ready.wait_for_work();
        deed(&bench, job);
        bench.ready.open();
        let state = bench.ended(job);
        let knows = {
            let view = bench.host.session().view(bench.owner).unwrap();
            view.knowledge.heard().knows(file)
        };
        match expected {
            Some(expected) => assert_eq!((state, knows), (expected, false)),
            None => {
                assert!(matches!(state, JobState::Done { .. }), "{state:?}");
                assert!(knows);
            }
        }
    }
}
