//! Файлы, которые пишут службы: чьи они, пока их не приняли, и что от них остаётся после падения.
use super::{
    draft_book::Disk,
    drafts::{self, FileSeen, Placed},
    endings::Place,
    *,
};

/// Кладёт файл с таким содержимым по этой книге. Приём ещё впереди.
fn placed(book: &DraftBook, place: drafts::Place, content: &str) -> Result<Placed, Refusal> {
    let draft = book.draft(place, content, None)?;
    std::fs::write(draft.path(), content).unwrap();
    draft.seal()?.publish()
}

/// Приём кончился так.
fn decide(book: &DraftBook, file: Placed, is_kept: bool) {
    if is_kept {
        Placed::keep_all(vec![file]);
    } else {
        drop(file);
    }
    tidied(book);
}

/// Убирают в стороне: дожидаются, пока уберут.
fn tidied(book: &DraftBook) {
    let deadline = Instant::now() + PATIENCE;
    while !book.is_tidy() {
        assert!(Instant::now() < deadline, "уборка так и не кончилась");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn by_content(place: &Place) -> drafts::Place {
    drafts::Place::ByContent {
        folder: place.folder(),
        extension: "dat".to_owned(),
        part: 0,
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
    let draft = book.draft(drafts::Place::Exactly(place.piece(1)), &made_for, None);
    let draft = draft.unwrap();
    std::fs::write(draft.path(), b"piece 1").unwrap();
    let placed = draft.seal().unwrap().publish().unwrap();
    std::mem::forget(placed);
    forget_the_run(place);
    made_for
}

/// Так падает программа: ничего за собой не убрав. Замок на странице при этом отпускает система.
fn forget_the_run(place: &Place) {
    let pages = std::fs::read_dir(place.book_folder()).unwrap().flatten();
    for page in pages.filter(|page| page.file_name() != "made") {
        std::fs::remove_dir_all(page.path()).unwrap();
    }
}

/// Программу убили, когда файл уже стоял на месте, а правку о нём ещё не приняли. Повтор той же просьбы берёт его готовым. Файл с тех пор изменили или просят теперь при
/// других настройках — это уже не он: за своё его не выдают и не трогают.
#[test]
fn a_file_of_a_crashed_run_is_taken_ready() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Since {
        Nothing,
        ChangedByHand,
        OtherSettings,
    }
    for since in [Since::Nothing, Since::ChangedByHand, Since::OtherSettings] {
        let place = Place::new(&format!("crashed-{since:?}"));
        let input = place.input(&["relinks"]);
        let killed = place.bench();
        killed.host.refuse_edits(NoEdits::Parting);
        killed.ready.open();
        killed.orders(killed.owner, "file.write", input.clone());
        let deadline = Instant::now() + PATIENCE;
        while place.files() != ["film.1.dat"] || marks(&place) == 0 {
            assert!(Instant::now() < deadline, "файл так и не встал");
            std::thread::sleep(Duration::from_millis(1));
        }
        std::mem::forget(killed);
        forget_the_run(&place);

        if since == Since::ChangedByHand {
            std::fs::write(place.piece(1), b"changed by hand").unwrap();
        }
        let before = std::fs::read(place.piece(1)).unwrap();
        let bench = place.bench();
        if since == Since::OtherSettings {
            bench.chosen.lock().unwrap().calm = Duration::from_secs(7);
        }
        bench.ready.open();
        let job = bench.orders(bench.owner, "file.write", input);
        let state = bench.ended(job);
        let written = bench.written.load(Ordering::SeqCst);
        if since != Since::Nothing {
            assert_eq!(why(&state), reasons::PLACE_TAKEN, "{since:?}");
            assert_eq!(written, 1, "{since:?}: чужое сошло за своё");
            assert_eq!(std::fs::read(place.piece(1)).unwrap(), before);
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

/// Черновик дописан и закрыт, а поток кодера ещё не всё сбросил и пишет дальше. Сумма и имя такого файла уже врут, поэтому на место он не встаёт, чем бы ни должен был стать:
/// новым файлом, файлом по содержимому или заменой прежнего.
#[test]
fn a_draft_written_after_it_was_sealed_takes_no_place() {
    let refused = |outcome: Result<Placed, Refusal>, place: &Place, files: &[&str]| {
        let Err(refusal) = outcome else {
            panic!("недописанное встало на место");
        };
        assert_eq!(reason(&refusal), reasons::RESULT_NOT_STORED);
        assert_eq!(place.files(), files);
    };
    let place = Place::new("still-written");
    let book = place.book();
    for goal in [drafts::Place::Exactly(place.piece(1)), by_content(&place)] {
        let draft = book.draft(goal, "still", None).unwrap();
        let path = draft.path().to_owned();
        std::fs::write(&path, "half").unwrap();
        let ready = draft.seal().unwrap();
        std::fs::write(&path, "half and the rest").unwrap();
        refused(ready.publish(), &place, &[]);
    }
    std::fs::write(place.piece(1), "former").unwrap();
    let agreed = FileSeen::at(&place.piece(1)).unwrap();
    let draft = book.draft_over(place.piece(1), agreed, None).unwrap();
    let path = draft.path().to_owned();
    let ready = draft.seal().unwrap();
    std::fs::write(&path, "the rest").unwrap();
    let outcome = drafts::publish_over(ready, || Ok(()));
    let outcome = outcome.map_err(|why| match why {
        kernel::NotPublished::Refused(refusal) => refusal,
        other => panic!("{other:?}"),
    });
    refused(outcome, &place, &["film.1.dat"]);
    assert_eq!(std::fs::read_to_string(place.piece(1)).unwrap(), "former");
}

/// Готовое от упавшего запуска взяли, а правку снова не приняли. Файл остаётся: может быть, его приняли ещё тогда. И взять его можно в третий раз.
#[test]
fn a_file_of_a_crashed_run_is_never_deleted() {
    let place = Place::new("never-deleted");
    let made_for = crash(&place);
    let book = place.book();
    book.sweep();
    for _ in 0..2 {
        let made = book.made_before(&made_for, None).unwrap();
        assert!(book.made_before(&made_for, None).is_none(), "взяли двое");
        decide(&book, made.publish().unwrap(), false);
        assert_eq!(place.files(), ["film.1.dat"]);
    }
    let made = book.made_before(&made_for, None).unwrap();
    decide(&book, made.publish().unwrap(), true);
    assert!(book.made_before(&made_for, None).is_none());
    assert_eq!((place.files().len(), marks(&place)), (1, 0));
}

/// Файл стоит на месте, а решения о нём ещё нет. Такой же заказ не берёт его готовым ни в этой программе, ни в соседней, и чужая уборка о нём помнит:
/// откажут первой работе — и файла не станет.
#[test]
fn a_file_still_awaited_is_not_lent_to_others() {
    let place = Place::new("not-lent");
    let (book, neighbour) = (place.book(), place.book());
    let first = placed(&book, drafts::Place::Exactly(place.piece(1)), "same").unwrap();
    assert!(book.made_before("same", None).is_none());
    assert!(neighbour.made_before("same", None).is_none());
    neighbour.sweep();
    assert_eq!(marks(&place), 1);
    decide(&book, first, false);
    assert_eq!((place.files().len(), marks(&place)), (0, 0));
}

/// Пометка уже есть, а файл ещё не переехал. Уборка, которая пришла в этот миг, её не трогает: упади программа следом, о файле не помнил бы никто.
#[test]
fn a_mark_that_is_ahead_of_its_file_survives_a_sweep() {
    let place = Place::new("ahead");
    let (book, neighbour) = (place.book(), place.book());
    let draft = book.draft(by_content(&place), "soon", None).unwrap();
    let made = (draft.path(), "sum");
    let mark = book.mark("soon", made, &place.piece(1)).unwrap();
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
    let draft = book.draft(by_content(&place), "soon", None).unwrap();
    let made = (draft.path(), "sum");
    let mark = book.mark("soon", made, &place.piece(1)).unwrap();
    let made = place.book_folder().join("made");
    let whole = std::fs::read_dir(&made).unwrap().next().unwrap().unwrap();
    let mut half = whole.path().into_os_string();
    mark.erase();
    half.push(format!(".{}.0.tmp", std::process::id()));
    let half = std::path::PathBuf::from(half);
    std::fs::write(&half, b"{\"place\":").unwrap();
    for own in [&book, &neighbour] {
        own.sweep();
        assert!(own.made_before("soon", None).is_none());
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
        let draft = book.draft(drafts::Place::Exactly(place.piece(1)), "same", None);
        draft.map_err(|refusal| refusal.reason).unwrap()
    });
    assert_ne!(drafts[0].path(), drafts[1].path());
}

/// Заменяют только с согласия, и согласие — на тот файл, который человек видел. Просьба ждала очереди или файл писали, а прежний тем временем поправили, стёрли или
/// положили другой — чужое цело, а черновика не остаётся. Права заменённого прежние.
#[test]
fn only_the_file_agreed_on_is_replaced() {
    type Meanwhile = fn(&std::path::Path);
    let edited: Meanwhile = |place| std::fs::write(place, "edited").unwrap();
    let moved_over: Meanwhile = |place| {
        let other = place.with_extension("other");
        std::fs::write(&other, "other").unwrap();
        std::fs::rename(other, place).unwrap();
    };
    let gone: Meanwhile = |place| std::fs::remove_file(place).unwrap();
    let cases = [
        (None, "new"),
        (Some(edited), "edited"),
        (Some(moved_over), "other"),
        (Some(gone), ""),
    ];
    // Файл меняют, пока просьба ждёт очереди, или уже при написанном черновике.
    for (case, (meanwhile, expected)) in cases.into_iter().enumerate() {
        for is_waiting in [true, false] {
            let place = Place::new(&format!("over-{case}-{is_waiting}"));
            let book = place.book();
            let target = place.piece(1);
            std::fs::write(&target, "former").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let private = std::fs::Permissions::from_mode(0o600);
                std::fs::set_permissions(&target, private).unwrap();
            }
            let agreed = FileSeen::at(&target).unwrap();
            let change = || meanwhile.iter().for_each(|change| change(&target));
            if is_waiting {
                change();
            }
            let draft = book.draft_over(target.clone(), agreed, None).unwrap();
            std::fs::write(draft.path(), "new").unwrap();
            if !is_waiting {
                change();
            }
            match drafts::publish_over(draft.seal().unwrap(), || Ok(())) {
                // Даже брошенный остаётся: прежнего не вернуть, и убрать его значило бы оставить человека ни с чем.
                Ok(placed) => {
                    assert!(meanwhile.is_none(), "случай {case}");
                    decide(&book, placed, false);
                }
                Err(why) => {
                    let kernel::NotPublished::Refused(refusal) = why else {
                        panic!("случай {case}: {why:?}");
                    };
                    assert!(meanwhile.is_some(), "случай {case}: {refusal:?}");
                    assert_eq!(reason(&refusal), reasons::PLACE_TAKEN);
                    // С этим видом можно согласиться и попросить снова.
                    let lies = refusal.details["lies"].clone();
                    let lies = serde_json::from_value::<Option<FileSeen>>(lies).unwrap();
                    assert_eq!(lies, FileSeen::at(&target));
                }
            }
            let left = std::fs::read_to_string(&target).unwrap_or_default();
            assert_eq!(left, expected, "случай {case}");
            #[cfg(unix)]
            if meanwhile.is_none() {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = std::fs::metadata(&target).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600, "права стали другими");
            }
            let files = usize::from(!expected.is_empty());
            assert_eq!((place.files().len(), marks(&place)), (files, 0));
        }
    }
}

/// Служба, которая кладёт файл поверх лежащего: `place` — куда, `agreed` — вид, на который согласились, `greedy` — положить ли рядом ещё один.
struct Replacing(Gate, OnInputs);

/// Что случается каждый раз, когда спрашивают её входы: так монтаж правят наперегонки с ней.
type OnInputs = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;

impl craft::Craft for Replacing {
    type Input = ReplacingInput;
    type Errand = ReplacingInput;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "file.replace",
            summary: "Заменяет файл.",
            ..Listening.described()
        }
    }

    fn order(
        &self,
        input: ReplacingInput,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<ReplacingInput>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, input))
    }

    fn inputs(&self, _: &ReplacingInput, _: &Project, _: &Knowledge) -> craft::Inputs {
        self.1.lock().unwrap().iter().for_each(|happens| happens());
        craft::Inputs::none("ей нечего читать")
    }

    fn make(
        &self,
        errand: &ReplacingInput,
        underway: &underway::Underway<'_>,
    ) -> Result<craft::Made, Refusal> {
        // Просьба стояла в очереди.
        self.0.pass();
        let place = errand.place.clone();
        let told = serde_json::Map::new();
        let Some(agreed) = errand.agreed.clone() else {
            let draft = underway.draft(drafts::Place::Exactly(place))?;
            std::fs::write(draft.path(), "new").unwrap();
            let file = draft.seal()?;
            return Ok(craft::Made::told(told).with_files([file]));
        };
        let draft = underway.draft_over(place, agreed)?;
        std::fs::write(draft.path(), "new").unwrap();
        let made = craft::Made::replacing(told, draft.seal()?);
        if !errand.greedy {
            return Ok(made);
        }
        let beside = drafts::Place::Exactly(errand.place.with_extension("beside"));
        let beside: drafts::Ready = underway.draft(beside)?.seal()?;
        Ok(made.with_files([beside]))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct ReplacingInput {
    place: std::path::PathBuf,
    #[serde(default)]
    agreed: Option<FileSeen>,
    #[serde(default)]
    greedy: bool,
}

/// Рядом с заменой служба просит положить ещё один файл. Не вышел бы он — прежнего было бы уже не вернуть, поэтому такая просьба кончается, пока на диске ничего не
/// тронуто. Правку рядом с заменой не собрать вовсе: поля [`craft::Made`] закрыты.
#[test]
fn nothing_goes_beside_a_replacement() {
    let place = Place::new("greedy");
    let target = place.piece(1);
    std::fs::write(&target, "former").unwrap();
    let gate = Gate::default();
    gate.open();
    let bench = Bench::serving(Arc::new(Of(Replacing(gate, Default::default()))), |tools| {
        tools.drafts = place.book();
    });
    let agreed = FileSeen::agreed_by_person(&target);
    let input = json!({ "place": target, "agreed": agreed, "greedy": true });
    let job = bench.orders(bench.owner, "file.replace", input);
    assert_eq!(why(&bench.ended(job)), reasons::CRASHED);
    bench.quiet("file.replace");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "former");
    assert_eq!(place.files(), ["film.1.dat"]);
}

/// Файл уже заменён, а монтаж правят и правят: сценарий или другой клиент. Прежнего файла не вернуть, поэтому и отказывать не в чем: работа готова, и рассказ о ней цел.
#[test]
fn a_replaced_file_is_told_about_whatever_happens_next() {
    let place = Place::new("replaced-in-a-storm");
    let target = place.piece(1);
    std::fs::write(&target, "former").unwrap();
    let gate = Gate::default();
    gate.open();
    let storm = OnInputs::default();
    let service = Replacing(gate, Arc::clone(&storm));
    let bench = Bench::serving(Arc::new(Of(service)), |tools| {
        tools.drafts = place.book();
    });
    let (host, owner, seen) = (bench.host.clone(), bench.owner, target.clone());
    let turn = AtomicU64::new(0);
    *storm.lock().unwrap() = Some(Box::new(move || {
        if std::fs::read_to_string(&seen).unwrap() != "new" {
            return;
        }
        let second = turn.fetch_add(1, Ordering::SeqCst).cast_signed() + 1;
        let at = Time::from_ticks(second * crate::model::time::TICKS_PER_SECOND);
        let command = EditorCommand::AddMarker { at };
        let place = crate::model::project::Place::MAIN;
        host.session().apply(owner, place, command).unwrap();
    }));
    let input = json!({ "place": target, "agreed": FileSeen::at(&target) });
    let job = bench.orders(bench.owner, "file.replace", input);
    let state = bench.ended(job);
    storm.lock().unwrap().take();
    assert!(
        matches!(state, JobState::Done { result: Some(_) }),
        "{state:?}"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
}

/// Вся дорога согласия. Просьба без него — отказ, а в нём вид лежащего. Согласились, а пока просьба стояла в очереди, файл стал другим — снова отказ, и чужое цело.
/// Согласились на то, что лежит, — заменён.
#[test]
fn consent_belongs_to_the_file_that_was_seen() {
    let place = Place::new("consent");
    let target = place.piece(1);
    std::fs::write(&target, "former").unwrap();
    let mut agreed = Value::Null;
    for step in 0..3 {
        let gate = Gate::default();
        let own = gate.clone();
        let bench = Bench::serving(Arc::new(Of(Replacing(own, Default::default()))), |tools| {
            tools.drafts = place.book();
        });
        let input = json!({ "place": target, "agreed": agreed });
        let job = bench.orders(bench.owner, "file.replace", input);
        gate.wait_for_work();
        if step == 1 {
            std::fs::write(&target, "edited by hand").unwrap();
        }
        gate.open();
        let state = bench.ended(job);
        if step == 2 {
            assert!(matches!(state, JobState::Done { .. }), "{state:?}");
            assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
            continue;
        }
        assert_eq!(why(&state), reasons::PLACE_TAKEN);
        let expected = ["former", "edited by hand"][step];
        assert_eq!(std::fs::read_to_string(&target).unwrap(), expected);
        let JobState::Failed { refusal } = state else {
            unreachable!()
        };
        agreed = refusal.details["lies"].clone();
        assert!(agreed.is_string(), "{refusal:?}");
    }
    assert_eq!(place.files(), ["film.1.dat"]);
}

/// Готовое ждало приёма, а файл на его месте тем временем заменили: рука человека, другая программа или соседняя работа, которой разрешили. Правку отвергли — убирают
/// только своё, а своего там уже нет.
#[test]
fn a_refused_work_never_removes_a_file_that_is_not_its_own() {
    type Meanwhile = fn(&DraftBook, &std::path::Path);
    let by_hand: Meanwhile = |_, place| std::fs::write(place, "other 1").unwrap();
    let by_other_program: Meanwhile = |_, place| {
        let other = place.with_extension("other");
        std::fs::write(&other, "other 2").unwrap();
        std::fs::rename(other, place).unwrap();
    };
    let by_next_work: Meanwhile = |book, place| {
        let agreed = FileSeen::at(place).unwrap();
        let draft = book.draft_over(place.to_owned(), agreed, None).unwrap();
        std::fs::write(draft.path(), "other 3").unwrap();
        drop(drafts::publish_over(draft.seal().unwrap(), || Ok(())).unwrap());
    };
    let cases = [by_hand, by_other_program, by_next_work];
    for (case, meanwhile) in (1..).zip(cases) {
        let place = Place::new(&format!("not-own-{case}"));
        let book = place.book();
        let target = place.piece(1);
        let first = placed(&book, drafts::Place::Exactly(target.clone()), "piece 1").unwrap();
        meanwhile(&book, &target);
        decide(&book, first, false);
        let left = std::fs::read_to_string(&target).unwrap();
        assert_eq!(left, format!("other {case}"), "чужой файл стёрли");
        assert_eq!(marks(&place), 0);
    }
}

/// Один и тот же файл по содержимому сделали двое: две работы одного запуска или два запуска программы. Что решили о нём у одного, другой не узнает, поэтому
/// убирать его нельзя никому. Повтор отвергнутого заказа находит его готовым.
#[test]
fn a_file_named_by_its_content_is_never_taken_from_a_neighbour() {
    for is_other_run in [false, true] {
        for (first_is_kept, second_is_kept) in [(false, true), (true, false), (false, false)] {
            let name = format!("both-{is_other_run}-{first_is_kept}-{second_is_kept}");
            let place = Place::new(&name);
            let book = place.book();
            let neighbour = if is_other_run {
                place.book()
            } else {
                book.clone()
            };
            let first = placed(&book, by_content(&place), "same").unwrap();
            let second = placed(&neighbour, by_content(&place), "same").unwrap();
            assert_eq!(place.files().len(), 1);
            decide(&book, first, first_is_kept);
            decide(&neighbour, second, second_is_kept);
            assert_eq!(place.files().len(), 1, "{name}: принятое пропало");
            let made = book.made_before("same", None);
            assert_eq!(made.is_some(), !first_is_kept, "{name}");
        }
    }
}

/// Файл поставили ровно на то место, которое дало бы ему содержимое, и ждут правки. Другая работа или другой запуск нашли его там и приняли как свой. Правку
/// отвергли — файл остаётся, кто бы и как его ни ставил: имя обещает его всем.
#[test]
fn a_file_that_bears_the_name_of_its_content_is_everybodys() {
    let sum = {
        use sha2::{Digest as _, Sha256};
        let sum = Sha256::digest("same");
        sum.iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    for is_other_run in [false, true] {
        let place = Place::new(&format!("everybodys-{is_other_run}"));
        let book = place.book();
        let neighbour = if is_other_run {
            place.book()
        } else {
            book.clone()
        };
        let exactly = drafts::Place::Exactly(place.folder().join(format!("{sum}.dat")));
        let first = placed(&book, exactly, "same").unwrap();
        let second = placed(&neighbour, by_content(&place), "same").unwrap();
        decide(&neighbour, second, true);
        decide(&book, first, false);
        assert_eq!(place.files(), [format!("{sum}.dat")], "принятое пропало");
        // О непринятом помнят: повтор заказа найдёт его готовым.
        assert!(book.made_before("same", None).is_some());
    }
    // Там, где большие и малые буквы в имени не различают, это тот же самый файл.
    let place = Place::new("everybodys-in-capitals");
    let loud = format!("{}.dat", sum.to_uppercase());
    let exactly = drafts::Place::Exactly(place.folder().join(&loud));
    let book = place.book();
    decide(&book, placed(&book, exactly, "same").unwrap(), false);
    assert_eq!(place.files(), [loud]);
}

/// Под именем по содержимому лежит файл того же размера, но внутри другое. Это чужой файл: его не принимают за свой и не трогают. Подменили его уже после того, как
/// прочли, — тоже.
#[test]
fn the_same_size_is_not_the_same_file() {
    let place = Place::new("same-size");
    let book = place.book();
    let first = placed(&book, by_content(&place), "same").unwrap();
    decide(&book, first, true);
    let target = place.folder().join(&place.files()[0]);
    for is_late in [false, true] {
        // Запуск новый: о прошлых файлах он ничего не помнит и обязан прочесть.
        let next = place.book();
        std::fs::write(&target, "same").unwrap();
        let spoil = || std::fs::write(&target, "evil").unwrap();
        if !is_late {
            spoil();
        }
        let draft = next.draft(by_content(&place), "same", None).unwrap();
        std::fs::write(draft.path(), "same").unwrap();
        let ready = draft.seal().unwrap();
        if is_late {
            spoil();
        }
        let Err(refusal) = ready.publish() else {
            panic!("чужое приняли за своё");
        };
        assert_eq!(reason(&refusal), reasons::PLACE_TAKEN);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "evil");
        assert_eq!(place.files().len(), 1);
    }
}

/// Файл упавшего запуска подменили другим того же размера и с тем же временем записи. Готовым его не берут и не трогают.
#[test]
fn a_file_of_a_crashed_run_is_known_by_its_content() {
    let place = Place::new("crashed-content");
    let made_for = crash(&place);
    let target = place.piece(1);
    let written = std::fs::metadata(&target).unwrap().modified().unwrap();
    std::fs::write(&target, b"PIECE 1").unwrap();
    let file = std::fs::File::options().write(true).open(&target).unwrap();
    file.set_modified(written).unwrap();
    let book = place.book();
    assert!(book.made_before(&made_for, None).is_none());
    assert_eq!(std::fs::read(&target).unwrap(), b"PIECE 1");
    assert_eq!(marks(&place), 0, "о чужом больше не помнят");
}

/// Сумму больших файлов считают долго. Остановиться велели посреди счёта — бросают, черновика не остаётся, а готовое от упавшего запуска никуда не девается.
#[test]
fn counting_a_big_file_hears_the_stop() {
    let place = Place::new("counting");
    let made_for = crash(&place);
    let bench = place.bench();
    let order = kernel::JobOrder::new("trial", Priority::Interactive);
    bench.host.order_job(order).unwrap();
    let run = bench.host.start_next_job(&["trial"]).unwrap();
    run.give_up();
    let book = place.book();
    let steps = underway::Steps::of(&run);
    assert!(book.made_before(&made_for, Some(&steps)).is_none());
    let draft = book.draft(by_content(&place), "big", Some(steps)).unwrap();
    std::fs::write(draft.path(), "big").unwrap();
    let Err(refusal) = draft.seal() else {
        panic!("«Стоп» не услышали");
    };
    assert_eq!(refusal, underway::left());
    let _ = bench
        .host
        .finish_job(run, kernel::Outcome::Stopped, &Default::default());
    assert_eq!(place.files(), ["film.1.dat"]);
    assert!(book.made_before(&made_for, None).is_some(), "о нём забыли");
}

/// Диск завис на уборке после приёма. Работа к этому мигу кончена, и следующие итоги сдаются как ни в чём не бывало.
#[test]
fn a_cleanup_that_hangs_holds_nobody() {
    let place = Place::new("cleanup");
    let book = place.book();
    let own = book.clone();
    let bench = Bench::with(move |tools| tools.drafts = own);
    let dead = Gate::default();
    let gate = dead.clone();
    book.before_chores(move |_| gate.pass());
    bench.ready.open();
    bench.host.refuse_edits(NoEdits::Parting);
    let pieces = [1, 2].map(|number| {
        let folder = place.folder().join(number.to_string());
        std::fs::create_dir_all(&folder).unwrap();
        let mut input = place.input(&["relinks"]);
        input["place"] = json!(folder.join("film"));
        bench.orders(bench.owner, "file.write", input)
    });
    let last = bench.orders(bench.owner, "file.linger", json!({}));
    let listening = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(listening, "отложили", is_running);
    // Оба итога несут снова: первый примут, и на его пометке диск завис.
    bench.host.accept_edits(NoEdits::Parting);
    dead.wait_for_work();
    for job in [pieces[0], pieces[1], last] {
        let state = bench.ended(job);
        assert!(matches!(state, JobState::Done { .. }), "{state:?}");
    }
    dead.open();
    tidied(&book);
    assert_eq!(marks(&place), 0);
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
    let held = alive.draft(drafts::Place::Exactly(place.piece(7)), "alive", None);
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

/// Диск завис на уборке, а работы кончаются одна за другой. Поток у уборки один, и очередь к нему конечна: лишнее не копится, а остаётся следующему запуску.
#[test]
fn a_dead_disk_does_not_breed_threads() {
    let place = Place::new("one-cleaner");
    let book = place.book();
    let dead = Gate::default();
    let begun = Arc::<AtomicUsize>::default();
    {
        let (gate, begun) = (dead.clone(), Arc::clone(&begun));
        book.before_chores(move |_| {
            begun.fetch_add(1, Ordering::SeqCst);
            gate.pass();
        });
    }
    let done = Arc::<AtomicUsize>::default();
    let all = 5_000;
    for _ in 0..all {
        let done = Arc::clone(&done);
        book.aside(Disk::OfTheBook, move || {
            done.fetch_add(1, Ordering::SeqCst);
        });
    }
    dead.wait_for_work();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(begun.load(Ordering::SeqCst), 1, "у каждого дела свой поток");
    dead.open();
    tidied(&book);
    let done = done.load(Ordering::SeqCst);
    assert!((1..all).contains(&done), "очередь без предела: {done}");
}

/// Завис один диск, а файлы ставят и на другие. Уборка соседей его не ждёт: отвергнутое на живом диске исчезает, а пометка о нём свободна.
#[test]
fn a_dead_disk_stops_only_its_own_cleanup() {
    let place = Place::new("two-disks");
    let book = place.book();
    let dead = Gate::default();
    let gate = dead.clone();
    book.before_chores(move |disk| {
        if *disk == Disk::Device(u64::MAX) {
            gate.pass();
        }
    });
    book.aside(Disk::Device(u64::MAX), || ());
    dead.wait_for_work();
    let refused = placed(&book, drafts::Place::Exactly(place.piece(1)), "same").unwrap();
    drop(refused);
    let deadline = Instant::now() + PATIENCE;
    while !place.files().is_empty() || marks(&place) > 0 {
        assert!(Instant::now() < deadline, "уборка ждёт чужого диска");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!book.is_tidy(), "зависшее ещё не сделано");
    dead.open();
    tidied(&book);
}

/// О том, где лежит файл, говорят его приметы, а не диск: спросить зависший значило бы зависнуть и самому.
#[test]
fn a_file_knows_its_disk() {
    let place = Place::new("own-disk");
    std::fs::create_dir_all(place.folder()).unwrap();
    std::fs::write(place.piece(1), "x").unwrap();
    let look = tools::FileLook::at(place.piece(1));
    let gone = tools::FileLook::at(place.piece(2));
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let device = std::fs::metadata(place.piece(1)).unwrap().dev();
        assert_eq!(look.disk(), Disk::Device(device));
    }
    assert_eq!(gone.disk(), Disk::of_path(&place.piece(1)));
}

/// Программа ушла по-хорошему. На диск её книга при этом не ходит: зависни он, выход ждал бы его вечно. Страница остаётся без замка, и убирает её следующий запуск.
#[test]
fn a_book_is_closed_without_the_disk() {
    let place = Place::new("closing-book");
    let book = place.book();
    drop(book.draft(by_content(&place), "any", None).unwrap());
    let pages = || {
        let pages = std::fs::read_dir(place.book_folder()).unwrap().flatten();
        pages.filter(|page| page.file_name() != "made").count()
    };
    assert_eq!(pages(), 1);
    drop(book);
    assert_eq!(pages(), 1, "закрываясь, сходили на диск");
    place.book().sweep();
    assert_eq!(pages(), 0);
}

/// Из двух файлов встал один. Половины не бывает: убирают и его.
#[test]
fn half_of_the_files_is_not_left() {
    let place = Place::new("half");
    let book = place.book();
    let ready = |number: u64| -> drafts::Ready {
        let draft = book.draft(drafts::Place::Exactly(place.piece(number)), "half", None);
        draft.unwrap().seal().unwrap()
    };
    let both = vec![ready(1), ready(2)];
    std::fs::write(place.piece(2), b"mine").unwrap();
    let placed = drafts::publish(both, || Ok(()), || Ok(()));
    let Err(kernel::NotPublished::Refused(refusal)) = placed else {
        panic!("место было занято");
    };
    assert_eq!(reason(&refusal), reasons::PLACE_TAKEN);
    tidied(&book);
    assert_eq!(place.files(), ["film.2.dat"]);
}

/// Файлов много, а остановиться велели после первого. Остальные уже не ставят, и первый убирают.
#[test]
fn the_rest_of_the_files_hears_the_stop() {
    let place = Place::new("rest");
    let book = place.book();
    let ready = |number: u64| -> drafts::Ready {
        let draft = book.draft(drafts::Place::Exactly(place.piece(number)), "rest", None);
        draft.unwrap().seal().unwrap()
    };
    let all = (1..=3).map(ready).collect();
    let asked = AtomicUsize::new(0);
    let next = || {
        asked.fetch_add(1, Ordering::SeqCst);
        Err(kernel::NotPublished::Stopped)
    };
    let placed = drafts::publish(all, || Ok(()), next);
    assert!(matches!(placed, Err(kernel::NotPublished::Stopped)));
    assert_eq!(asked.into_inner(), 1);
    tidied(&book);
    assert_eq!(place.files(), Vec::<String>::new());
}
