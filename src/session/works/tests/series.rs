//! Служба, которой дают список: на каждую часть своя работа, а просьба у окна одна.
use super::*;
use crate::session::works::craft::{Described, Yields};
use clerk::{Clerk, Counted, Look};

/// Берёт список слов. Слово «broken» не выходит. Считает, сколько работ составила.
#[derive(Default)]
struct Spelling {
    gate: Gate,
    composed: Arc<AtomicUsize>,
    /// Здесь просьбу держат, пока её составляют.
    composing: Option<Gate>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Words {
    words: Vec<String>,
}

impl craft::Craft for Spelling {
    type Input = Words;
    type Errand = String;

    fn described(&self) -> Described {
        Described {
            id: "words.spell",
            ..Listening.described()
        }
    }

    fn yields(&self) -> Yields<Words> {
        Yields::Many(|input| {
            let words = input.words.into_iter();
            words.map(|word| Words { words: vec![word] }).collect()
        })
    }

    fn order(&self, input: Words, asking: &Asking<'_>) -> Result<craft::Ordered<String>, Refusal> {
        self.composed.fetch_add(1, Ordering::SeqCst);
        if let Some(gate) = &self.composing {
            gate.pass();
        }
        let word = input.words.into_iter().next().unwrap_or_default();
        if word.is_empty() {
            return Err(Refusal::new(RefusalCode::Malformed).because("word.empty"));
        }
        Ok(craft::Ordered::about(asking.frozen()?, word))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

    fn inputs(&self, _: &String, _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, word: &String, _: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        self.gate.pass();
        if word == "broken" {
            return Err(Refusal::new(RefusalCode::Failed).because("word.broken"));
        }
        let told = serde_json::Map::from_iter([("word".to_owned(), json!(word))]);
        Ok(craft::Made::told(told))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::StandIn
    }
}

fn spelling(gate: &Gate) -> Bench {
    let service = Spelling {
        gate: gate.clone(),
        ..Default::default()
    };
    Bench::serving(Arc::new(Of(service)), |_| ())
}

/// Просьба на пять слов, а возьмут из одной три. Отказывают сразу, и ни одной работы для этого не составляют: на сотне тысяч это стоило бы памяти.
#[test]
fn a_list_too_long_is_refused_before_it_is_composed() {
    let composed = Arc::<AtomicUsize>::default();
    let service = Spelling {
        composed: Arc::clone(&composed),
        ..Default::default()
    };
    let limits = ClientSettings {
        jobs_in_series: 3,
        ..ClientSettings::default()
    };
    let bench = Bench::made_of(limits, Some(Arc::new(Of(service))), |_| ());
    let ask = |words: &[&str]| bench.acts(bench.owner, "words.spell", json!({ "words": words }));
    let refusal = ask(&["one"; 5]).unwrap_err();
    assert_eq!(reason(&refusal), reasons::JOB_SERIES_TOO_LONG);
    assert_eq!(
        (&refusal.details["most"], &refusal.details["got"]),
        (&json!(3), &json!(5))
    );
    assert_eq!(composed.load(Ordering::SeqCst), 0);
    assert!(ask(&["one"; 3]).is_ok());
}

/// Просьба у работ одна на всех, сколько бы их ни вышло: своя копия у каждой заняла бы у большого списка гигабайты.
#[test]
fn a_big_order_is_kept_once() {
    let bench = Bench::new();
    let open = bench.host.everywhere();
    let asked = kernel::Asked {
        client: bench.owner.client(),
        operation: OperationId::new("big").unwrap(),
        project: open.project,
        variant: VariantId::MAIN,
        frozen: open.documents,
        remembered: None,
        files: Vec::new(),
        rights: Vec::new(),
        warrant: None,
        jobs_at_most: 100,
    };
    let settings = fake::settings().now();
    let memory = bench.engine.works.tools().memory();
    let asking = Asking {
        asked: &asked,
        models: memory.models.catalogue(),
        settings: &settings,
        memory: &memory,
        number: craft::RequestNumber::next(),
        kept: &target::Kept::default(),
    };
    let input = json!({ "words": vec!["word"; 100] });
    let composed = service::compose(&Spelling::default(), &input, &asking);
    let Ok(Acted::OrderedAll(series)) = composed else {
        panic!("ждали работ");
    };
    let requests = series.jobs.into_iter().map(|own| {
        let parcel = own.order.errand.unwrap();
        let parcel = parcel.open::<service::Parcel<String>>().unwrap();
        parcel.request()
    });
    let requests: Vec<_> = requests.collect();
    assert_eq!(requests.len(), 100);
    assert!(requests.iter().all(|own| Arc::ptr_eq(own, &requests[0])));
}

/// Одно слово из трёх не вышло, а остальные готовы. Негодное видно сразу — не заводят ни одной.
#[test]
fn a_list_becomes_as_many_jobs() {
    let gate = Gate::default();
    gate.open();
    let bench = spelling(&gate);
    let ask = |words: &[&str]| bench.acts(bench.owner, "words.spell", json!({ "words": words }));
    let told = ask(&["one", "broken", "three"]).unwrap();
    let jobs = told["jobs"].as_array().unwrap().iter();
    let ends: Vec<_> = jobs
        .map(|job| bench.ended(JobId(job.as_u64().unwrap())))
        .collect();
    let word = |word: &str| JobState::Done {
        result: Some(json!({ "word": word })),
    };
    assert_eq!(ends[0], word("one"));
    assert_eq!(why(&ends[1]), "word.broken");
    assert_eq!(ends[2], word("three"));

    let jobs = |bench: &Bench| {
        let session = bench.host.session();
        match session.handle(bench.owner, RequestId(0), Request::Situation) {
            ServerMessage::Situation { situation, .. } => situation.jobs.len(),
            other => panic!("ждали положения дел: {other:?}"),
        }
    };
    let before = jobs(&bench);
    assert_eq!(reason(&ask(&["one", ""]).unwrap_err()), "word.empty");
    assert_eq!(jobs(&bench), before);
    let list = bench.host.session();
    let (list, _) = list.capabilities();
    let own = list.iter().find(|own| own.id == "words.spell").unwrap();
    assert_eq!(own.output["required"], json!(["jobs"]));
}

/// У окна просьба одна: видно, сколько из неё готово, и остановить можно всё разом.
#[test]
fn the_window_sees_one_order() {
    let gate = Gate::default();
    let bench = spelling(&gate);
    let session = bench.host.session();
    let ear = bench.host.ear_for_tick();
    let clerk = Clerk::new(session.clone(), bench.owner, ear.waker());
    let ticket = clerk.ask(Action {
        operation: OperationId::new("window").unwrap(),
        seen: Some(session.view(bench.owner).unwrap().event),
        action: "words.spell".to_owned(),
        input: json!({ "words": ["one", "two", "three"] }),
    });
    gate.wait_for_work();
    let look = || ticket.look(&session, bench.owner);
    let counted = |over| Some(Counted { over, all: 3 });
    let deadline = Instant::now() + PATIENCE;
    while look().counted.is_none() {
        assert!(Instant::now() < deadline, "просьба так и не принята");
        std::thread::sleep(Duration::from_millis(1));
    }
    let going = |share: f32| JobState::Running {
        progress: Some(share),
    };
    let state = going(0.0);
    assert_eq!(
        look(),
        Look {
            state,
            counted: counted(0)
        }
    );
    ticket.give_up(&session, bench.owner);
    assert_eq!(look().state, JobState::Stopping);
    assert_eq!(look().counted, counted(2));
    gate.open();
    while !look().state.is_over() {
        assert!(Instant::now() < deadline, "просьба так и не кончилась");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(look().counted, counted(3));
}

/// От одного слова отказались, пока просьбу ещё составляли, и больше о ней не вспоминали. Его работу останавливают, как только она появилась, остальные идут дальше.
#[test]
fn one_of_the_list_is_given_up_before_it_exists() {
    let (gate, composing) = (Gate::default(), Gate::default());
    let service = Spelling {
        gate: gate.clone(),
        composing: Some(composing.clone()),
        ..Default::default()
    };
    let bench = Bench::serving(Arc::new(Of(service)), |_| ());
    let session = bench.host.session();
    let ear = bench.host.ear_for_tick();
    let clerk = Clerk::new(session.clone(), bench.owner, ear.waker());
    let ticket = clerk.ask(Action {
        operation: OperationId::new("window").unwrap(),
        seen: Some(session.view(bench.owner).unwrap().event),
        action: "words.spell".to_owned(),
        input: json!({ "words": ["one", "two", "three"] }),
    });
    composing.wait_for_work();
    ticket.give_up_nth(&session, bench.owner, 1);
    composing.open();
    let state = |at| ticket.look_at_nth(&session, bench.owner, at);
    let until = |what: &str, is_so: &dyn Fn() -> bool| {
        let deadline = Instant::now() + PATIENCE;
        while !is_so() {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    until("остановки второй", &|| {
        matches!(state(1), JobState::Cancelled | JobState::Stopping)
    });
    gate.open();
    until("конца", &|| (0..3).all(|at| state(at).is_over()));
    assert_eq!(state(1), JobState::Cancelled);
    for at in [0, 2] {
        assert!(matches!(state(at), JobState::Done { .. }), "{at}");
    }
}

/// Пишет каждое слово в свой файл, под именем по содержимому, и запоминает, по чему его узнают после падения.
struct Printing {
    folder: std::path::PathBuf,
    known: Arc<Mutex<Vec<(String, String)>>>,
}

impl craft::Craft for Printing {
    type Input = Words;
    type Errand = String;

    fn described(&self) -> Described {
        Described {
            id: "words.print",
            ..Listening.described()
        }
    }

    fn yields(&self) -> Yields<Words> {
        Spelling::default().yields()
    }

    fn order(&self, input: Words, asking: &Asking<'_>) -> Result<craft::Ordered<String>, Refusal> {
        Spelling::default().order(input, asking)
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

    fn inputs(&self, _: &String, _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(
        &self,
        word: &String,
        underway: &underway::Underway<'_>,
    ) -> Result<craft::Made, Refusal> {
        let draft = underway.draft(drafts::Place::ByContent {
            folder: self.folder.clone(),
            extension: "txt".to_owned(),
            part: 0,
        })?;
        std::fs::write(draft.path(), word).unwrap();
        let file = draft.seal()?;
        let words = file.made_for().unwrap().to_owned();
        self.known.lock().unwrap().push((word.clone(), words));
        Ok(craft::Made::told(Default::default()).with_files([file]))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::StandIn
    }
}

/// Просьба у частей одна, а файлы разные. Узнавай их после падения по одной просьбе — файл первой части сошёл бы за вторую. Повтор той же просьбы узнаёт каждый.
#[test]
fn files_of_one_order_are_told_apart() {
    let place = endings::Place::new("printed-list");
    let known = Arc::<Mutex<Vec<(String, String)>>>::default();
    let service = Printing {
        folder: place.folder(),
        known: Arc::clone(&known),
    };
    let bench = Bench::serving(Arc::new(Of(service)), |tools| tools.drafts = place.book());
    let print = || {
        let input = json!({ "words": ["one", "two"] });
        let told = bench.acts(bench.owner, "words.print", input).unwrap();
        for job in told["jobs"].as_array().unwrap() {
            let state = bench.ended(JobId(job.as_u64().unwrap()));
            assert!(matches!(state, JobState::Done { .. }), "{state:?}");
        }
        let mut known = std::mem::take(&mut *known.lock().unwrap());
        known.sort();
        known
    };
    let first = print();
    assert_eq!(first.len(), 2);
    assert_ne!(first[0].1, first[1].1, "два файла под одними словами");
    assert_eq!(print(), first);
    // Тот же проект открыли ещё раз. Каким по счёту он открыт, к файлу не относится: после перезапуска счёт другой.
    let again = Opened::new(bench.document());
    drop(bench.host.open(again).unwrap());
    assert_eq!(print(), first, "в слова попал номер открытия");
}
