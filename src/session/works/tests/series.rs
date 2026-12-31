//! Служба, которой дают список: на каждую часть своя работа, а просьба у окна одна.
use super::*;
use crate::session::works::craft::{Described, Yields};
use clerk::{Clerk, Counted, Look};

/// Берёт список слов. Слово «broken» не выходит.
struct Spelling(Gate);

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
        let word = input.words.into_iter().next().unwrap_or_default();
        if word.is_empty() {
            return Err(Refusal::new(RefusalCode::Malformed).because("word.empty"));
        }
        Ok(craft::Ordered::about(asking.frozen()?, word))
    }

    fn inputs(&self, _: &String, _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, word: &String, _: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        self.0.pass();
        if word == "broken" {
            return Err(Refusal::new(RefusalCode::Failed).because("word.broken"));
        }
        let told = serde_json::Map::from_iter([("word".to_owned(), json!(word))]);
        Ok(craft::Made::told(told))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

fn spelling(gate: &Gate) -> Bench {
    Bench::serving(Arc::new(Of(Spelling(gate.clone()))), |_| ())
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
        Spelling(Gate::default()).yields()
    }

    fn order(&self, input: Words, asking: &Asking<'_>) -> Result<craft::Ordered<String>, Refusal> {
        Spelling(Gate::default()).order(input, asking)
    }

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
        proof::Trial::Beside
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
}
