//! Файлы, которые пишут службы: чьи они, пока их не приняли, и что от них остаётся после падения.
use super::{
    drafts::{self, Draft as _, Placed},
    endings::Place,
    *,
};

/// Кладёт файл с таким содержимым по этой книге. Приём ещё впереди.
fn placed(book: &DraftBook, place: drafts::Place, content: &str) -> Result<Placed, Refusal> {
    let draft = book.draft(place, content)?;
    std::fs::write(draft.path(), content).unwrap();
    Box::new(draft.seal()?).publish()
}

fn by_content(place: &Place) -> drafts::Place {
    drafts::Place::ByContent {
        folder: place.folder(),
        extension: "dat".to_owned(),
    }
}

/// Сколько поставленных файлов помнит книга как непринятые.
fn marks(place: &Place) -> usize {
    let marks = std::fs::read_dir(place.book_folder().join("made"));
    marks.into_iter().flatten().count()
}

/// Программа упала, когда файл `piece 1` стоял на месте, а правку ещё не приняли. Ответ — слова, по которым его узнает повтор.
fn crash(place: &Place) -> String {
    let made_for = format!("{} 1", place.folder().join("film").display());
    let book = place.book();
    let draft = book.draft(drafts::Place::Exactly(place.piece(1)), &made_for);
    let draft = draft.unwrap();
    std::fs::write(draft.path(), b"piece 1").unwrap();
    let placed = Box::new(draft.seal().unwrap()).publish().unwrap();
    // Так падает программа: ничего за собой не убрав. Замок на странице при этом отпускает система.
    std::mem::forget(placed);
    let pages = std::fs::read_dir(place.book_folder()).unwrap().flatten();
    for page in pages.filter(|page| page.file_name() != "made") {
        std::fs::remove_dir_all(page.path()).unwrap();
    }
    made_for
}

/// Уборка такого файла не трогает, а повтор того же заказа берёт готовым. Файл с тех пор изменили — это уже не он.
#[test]
fn a_file_of_a_crashed_run_is_taken_ready() {
    for is_changed in [false, true] {
        let place = Place::new(&format!("crashed-{is_changed}"));
        crash(&place);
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
        // Работа кончается под замком, а пометка уходит чуть позже: диску под замком не место.
        let deadline = Instant::now() + PATIENCE;
        while marks(&place) > 0 {
            assert!(Instant::now() < deadline, "о принятом так и помнят");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(place.files(), ["film.1.dat"]);
    }
}

/// Готовое от упавшего запуска взяли, а правку снова не приняли. Файл остаётся: может быть, его приняли ещё тогда. И взять его можно в третий раз.
#[test]
fn a_file_of_a_crashed_run_is_never_deleted() {
    let place = Place::new("never-deleted");
    let made_for = crash(&place);
    let book = place.book();
    book.sweep();
    for _ in 0..2 {
        let made = book.made_before(&made_for).unwrap();
        assert!(book.made_before(&made_for).is_none(), "взяли двое");
        drop(Box::new(made).publish().unwrap());
        assert_eq!(place.files(), ["film.1.dat"]);
    }
    let made = book.made_before(&made_for).unwrap();
    Box::new(made).publish().unwrap().keep();
    assert!(book.made_before(&made_for).is_none());
    assert_eq!((place.files().len(), marks(&place)), (1, 0));
}

/// Файл стоит на месте, а решения о нём ещё нет. Такой же заказ не берёт его готовым ни в этой программе, ни в соседней, и чужая уборка о нём помнит:
/// откажут первой работе — и файла не станет.
#[test]
fn a_file_still_awaited_is_not_lent_to_others() {
    let place = Place::new("not-lent");
    let (book, neighbour) = (place.book(), place.book());
    let first = placed(&book, drafts::Place::Exactly(place.piece(1)), "same").unwrap();
    assert!(book.made_before("same").is_none());
    assert!(neighbour.made_before("same").is_none());
    neighbour.sweep();
    assert_eq!(marks(&place), 1);
    drop(first);
    assert_eq!((place.files().len(), marks(&place)), (0, 0));
}

/// Пометка уже есть, а файл ещё не переехал. Уборка, которая пришла в этот миг, её не трогает: упади программа следом, о файле не помнил бы никто.
#[test]
fn a_mark_that_is_ahead_of_its_file_survives_a_sweep() {
    let place = Place::new("ahead");
    let (book, neighbour) = (place.book(), place.book());
    let draft = book.draft(by_content(&place), "soon").unwrap();
    let mark = book.mark("soon", draft.path(), &place.piece(1)).unwrap();
    neighbour.sweep();
    book.sweep();
    assert_eq!(marks(&place), 1);
    drop((mark, draft, book));
    neighbour.sweep();
    assert_eq!(marks(&place), 0, "мёртвая пометка ни о чём");
}

/// Пометку пишут в два приёма: рядом и на место. Недописанную не примет за готовую ни уборка, ни повтор того же заказа, своя она или соседская: у того, кто
/// её пишет, пропал бы файл из-под рук. А после мёртвого запуска её убирают.
#[test]
fn a_mark_still_being_written_is_nobody_elses() {
    let place = Place::new("half-mark");
    let (book, neighbour) = (place.book(), place.book());
    let draft = book.draft(by_content(&place), "soon").unwrap();
    let mark = book.mark("soon", draft.path(), &place.piece(1)).unwrap();
    let made = place.book_folder().join("made");
    let whole = std::fs::read_dir(&made).unwrap().next().unwrap().unwrap();
    let mut half = whole.path().into_os_string();
    mark.erase();
    half.push(format!(".{}.0.tmp", std::process::id()));
    let half = std::path::PathBuf::from(half);
    std::fs::write(&half, b"{\"place\":").unwrap();
    for own in [&book, &neighbour] {
        own.sweep();
        assert!(own.made_before("soon").is_none());
        assert!(half.exists(), "пометку увели из-под рук");
    }
    drop((draft, book));
    neighbour.sweep();
    assert!(!half.exists(), "от мёртвого осталась половина пометки");
}

/// Номера процессов повторяются, а черновики двух запусков в одной папке — никогда: иначе второй получил бы отказ, а уборка первого стёрла бы живое.
#[test]
fn drafts_of_two_runs_never_share_a_name() {
    let place = Place::new("two-runs");
    let books = [place.book(), place.book()];
    let drafts = books.each_ref().map(|book| {
        let draft = book.draft(drafts::Place::Exactly(place.piece(1)), "same");
        draft.map_err(|refusal| refusal.reason).unwrap()
    });
    assert_ne!(drafts[0].path(), drafts[1].path());
}

/// Заменяют только с согласия, и согласие — на тот файл, который там лежал. Пока писали новый, прежний поправили или на пустое место положили другой — чужое цело, а
/// черновика не остаётся. Права заменённого прежние.
#[test]
fn only_the_file_agreed_on_is_replaced() {
    for (case, (was, becomes)) in [
        (Some("old"), None),
        (None, None),
        (Some("old"), Some("edited by hand")),
        (None, Some("somebody else's")),
    ]
    .into_iter()
    .enumerate()
    {
        let place = Place::new(&format!("over-{case}"));
        let book = place.book();
        let target = place.piece(1);
        if let Some(was) = was {
            std::fs::write(&target, was).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let private = std::fs::Permissions::from_mode(0o600);
                std::fs::set_permissions(&target, private).unwrap();
            }
        }
        let draft = book.draft(drafts::Place::over(target.clone()), "over");
        let draft = draft.unwrap();
        std::fs::write(draft.path(), "new").unwrap();
        if let Some(becomes) = becomes {
            std::fs::write(&target, becomes).unwrap();
        }
        let placed = Box::new(draft.seal().unwrap()).publish();
        let expected = becomes.unwrap_or("new");
        assert_eq!(placed.is_ok(), becomes.is_none(), "случай {case}");
        match placed {
            // Даже брошенный остаётся: прежнего не вернуть, и убрать его значило бы оставить человека ни с чем.
            Ok(placed) => drop(placed),
            Err(refusal) => assert_eq!(reason(&refusal), reasons::PLACE_TAKEN),
        }
        assert_eq!(std::fs::read_to_string(&target).unwrap(), expected);
        #[cfg(unix)]
        if was.is_some() {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "права стали другими");
        }
        assert_eq!((place.files().len(), marks(&place)), (1, 0));
    }
}

/// Две работы сделали одно и то же, и файл у них один. Он исчезает, только если не принят ни у одной, в каком бы порядке ни решали.
#[test]
fn a_file_two_works_wait_for_goes_only_when_both_are_refused() {
    for (first_is_kept, second_is_kept) in [(false, false), (false, true), (true, false)] {
        let place = Place::new(&format!("both-{first_is_kept}-{second_is_kept}"));
        let book = place.book();
        let decide = |file: Placed, is_kept: bool| if is_kept { file.keep() } else { drop(file) };
        let first = placed(&book, by_content(&place), "same").unwrap();
        let second = placed(&book, by_content(&place), "same").unwrap();
        assert_eq!(place.files().len(), 1);
        decide(first, first_is_kept);
        assert_eq!(place.files().len(), 1, "второй он ещё нужен");
        decide(second, second_is_kept);
        let is_left = first_is_kept || second_is_kept;
        assert_eq!(place.files().len(), usize::from(is_left));
        assert_eq!(marks(&place), 0);
        // Принятый — уже не наш: третьей работе отказали, а он на месте.
        if is_left {
            drop(placed(&book, by_content(&place), "same").unwrap());
            assert_eq!(place.files().len(), 1);
        }
    }
}

/// Черновики упавшего запуска убирают при следующем. Живого запуска не трогают, и чужого файла тоже, что бы ни говорила пометка.
#[test]
fn drafts_of_a_crashed_run_are_swept() {
    let place = Place::new("swept");
    let book = place.book_folder();
    let crashed = book.join("1-1-0");
    std::fs::create_dir_all(&crashed).unwrap();
    std::fs::write(crashed.join("lock"), b"").unwrap();
    let left = place.folder().join(".fasticreator-draft-1-1-0-0.dat");
    std::fs::write(&left, b"half").unwrap();
    std::fs::write(crashed.join("0"), left.to_str().unwrap()).unwrap();
    let film = place.folder().join("film.mp4");
    std::fs::write(&film, b"mine").unwrap();
    std::fs::write(crashed.join("1"), film.to_str().unwrap()).unwrap();
    let alive = place.book();
    let held = alive.draft(drafts::Place::Exactly(place.piece(7)), "alive");
    let held = held.unwrap();
    // Номер процесса система отдала снова, и запись мёртвого указывает на живой черновик.
    std::fs::write(crashed.join("2"), held.path().to_str().unwrap()).unwrap();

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
    let placed = drafts::publish(both, || Ok(()), || ());
    let Err(kernel::NotPublished::Refused(refusal)) = placed else {
        panic!("место было занято");
    };
    assert_eq!(reason(&refusal), reasons::PLACE_TAKEN);
    assert_eq!(place.files(), ["film.2.dat"]);
}
