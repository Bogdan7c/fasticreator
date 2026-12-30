//! Концы работ: готовый файл встаёт на место, а ответы попадают в документ, только пока их ждут. Останавливают каждую ровно в опасном месте.
use super::*;
use std::path::PathBuf;

/// Папка, куда пишет [`Filing`].
struct Place(TempDir);

impl Place {
    fn new(name: &str) -> Self {
        Self(TempDir::new(name))
    }

    fn input(&self) -> Value {
        json!({ "place": self.0.file("film") })
    }

    fn piece(&self, number: u64) -> PathBuf {
        self.0.file(&format!("film.{number}.dat"))
    }

    /// Всё, что лежит в папке: и готовое, и забытые черновики.
    fn files(&self) -> Vec<String> {
        let folder = self.piece(1);
        let files = std::fs::read_dir(folder.parent().unwrap()).unwrap();
        let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<String> = names.collect();
        names.sort();
        names
    }
}

/// Файл готов, но ещё не на месте. Дождались — он встаёт; отменили, вход стал другим, открыли другой проект — от него не остаётся и черновика.
#[test]
fn a_file_takes_its_place_only_while_it_is_wanted() {
    type Deed = fn(&Bench, JobId);
    let cancel: Deed = |bench, job| {
        let session = bench.host.session();
        session.cancel_job(bench.owner, job).unwrap();
    };
    let turns_down: Deed = |bench, _| bench.turns_down();
    let opens: Deed = |bench, _| drop(bench.host.open(Opened::new(spoken_film().0)).unwrap());
    let marks: Deed = |bench, _| bench.person(EditorCommand::AddMarker { at: Time::ZERO });
    for (case, (deed, expected)) in [
        (cancel, Some(JobState::Cancelled)),
        (turns_down, Some(JobState::Outdated)),
        (opens, Some(JobState::Outdated)),
        (marks, None),
    ]
    .into_iter()
    .enumerate()
    {
        let place = Place::new(&format!("wanted-{case}"));
        let bench = Bench::new();
        let job = bench.orders(bench.owner, "file.write", place.input());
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

/// Файл уже переезжает: отменить поздно, об этом и говорят. А куски, которые встали на место раньше, остаются, когда отменили остальное.
#[test]
fn a_file_on_its_way_is_not_called_back() {
    let place = Place::new("on-its-way");
    let bench = Bench::new();
    let mut input = place.input();
    input["is_slow"] = json!(true);
    let job = bench.orders(bench.owner, "file.write", input);
    bench.ready.open();
    bench.moves.wait_for_work();
    let session = bench.host.session();
    let refused = session.cancel_job(bench.owner, job).unwrap_err();
    assert_eq!(reason(&refused), reasons::JOB_PUBLISHING);
    bench.moves.open();
    assert!(matches!(bench.ended(job), JobState::Done { .. }));
    assert_eq!(place.files(), ["film.1.dat"]);

    let place = Place::new("pieces");
    let bench = Bench::new();
    let mut input = place.input();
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

/// Работу перестали ждать, а поток очнулся с готовым файлом. Ставить его на место он уже не вправе.
#[test]
fn an_abandoned_thread_publishes_nothing() {
    let place = Place::new("abandoned");
    let bench = Bench::impatient(4);
    let job = bench.orders(bench.owner, "file.write", place.input());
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
    let bench = Bench::impatient(4);
    let mut input = place.input();
    input["is_slow"] = json!(true);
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
    std::fs::write(place.piece(1).with_file_name("flat"), b"not a folder").unwrap();
    let inside = place.piece(1).with_file_name("flat").join("film");
    let bench = Bench::new();
    let input = json!({ "place": inside });
    let job = bench.orders(bench.owner, "file.write", input);
    let state = bench.ended(job);
    assert_eq!(why(&state), reasons::RESULT_NOT_STORED);
    assert!(!format!("{state:?}").contains("flat"), "{state:?}");
}

/// Ответы для всех служб документ узнаёт вместе с концом работы. Вход стал другим или передумали — не узнаёт ничего.
#[test]
fn answers_reach_the_document_only_while_they_are_wanted() {
    type Deed = fn(&Bench, JobId);
    let cancel: Deed = |bench, job| {
        let session = bench.host.session();
        session.cancel_job(bench.owner, job).unwrap();
    };
    let turns_down: Deed = |bench, _| bench.turns_down();
    let opens: Deed = |bench, _| drop(bench.host.open(Opened::new(spoken_film().0)).unwrap());
    let marks: Deed = |bench, _| bench.person(EditorCommand::AddMarker { at: Time::ZERO });
    for (deed, expected) in [
        (cancel, Some(JobState::Cancelled)),
        (turns_down, Some(JobState::Outdated)),
        (opens, Some(JobState::Outdated)),
        (marks, None),
    ] {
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
