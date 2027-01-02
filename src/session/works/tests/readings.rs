//! Чтения служб: отвечает хозяин имени, из памяти, а не с диска.
use super::*;
use crate::session::works::craft::{Described, Telling};
use kernel::Reading;
use protocol::{Place, Read};

/// Подстава, которая помнит одно слово и рассказывает его под этим именем.
struct Recalling {
    id: &'static str,
    reading: &'static str,
}

impl craft::Craft for Recalling {
    type Input = Value;
    type Errand = ();

    fn described(&self) -> Described {
        Described {
            id: self.id,
            about: About::Beside,
            rights: &[Right::Network],
            acts_on: ActsOn::Whole,
            ..Listening.described()
        }
    }

    fn order(&self, _: Value, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), _: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        Ok(craft::Made::told(serde_json::Map::new()))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![Telling {
            id: self.reading,
            summary: "Что она помнит.",
            input: json!({ "type": "object" }),
            output: json!({ "type": "string" }),
            rights: &[Right::ReadContent],
            acts_on: ActsOn::Whole,
            refusals: &[],
        }]
    }

    fn read(&self, asked: &ReadingAsked<'_>, _: &tools::Memory) -> Result<Reading, Refusal> {
        Ok(Reading {
            items: json!(format!("{}: {}", self.id, asked.query)),
            next: None,
        })
    }

    fn trial(&self) -> proof::Trial {
        proof::Trial::StandIn
    }
}

fn recalling(id: &'static str, reading: &'static str) -> Bench {
    Bench::serving(Arc::new(Of(Recalling { id, reading })), |_| ())
}

impl Bench {
    pub(super) fn reads(&self, link: Link, query: &str, input: Value) -> Result<Value, Refusal> {
        self.reads_of(link, Place::root(VariantId::MAIN), query, input)
    }

    /// То же хозяину о другом месте.
    pub(super) fn reads_in(
        &self,
        place: Place,
        query: &str,
        input: Value,
    ) -> Result<Value, Refusal> {
        self.reads_of(self.owner, place, query, input)
    }

    fn reads_of(
        &self,
        link: Link,
        place: Place,
        query: &str,
        input: Value,
    ) -> Result<Value, Refusal> {
        let request = Request::Read(Read {
            query: query.to_owned(),
            input,
            place,
            state: Default::default(),
            at: None,
            page: None,
        });
        match self.host.session().handle(link, RequestId(2), request) {
            ServerMessage::Page { page, .. } => Ok(page.items),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали страницы: {other:?}"),
        }
    }
}

/// Имя своё у каждой службы, и право у чтения своё: заказывать её для этого не нужно.
#[test]
fn a_reading_is_answered_by_its_own_service() {
    let bench = recalling("memory.keep", "memory.word");
    let answer = bench.reads(bench.owner, "memory.word", json!({}));
    assert_eq!(answer.unwrap(), "memory.keep: memory.word");
    let models = bench.reads(bench.owner, models::LIST, json!({})).unwrap();
    assert!(models.as_array().unwrap().len() > 1);
    let allowed = bench.guest("reader", &[Right::ReadContent]);
    assert!(bench.reads(allowed, "memory.word", json!({})).is_ok());
    let other = bench.guest("other", &[Right::Network]);
    let refused = bench.reads(other, "memory.word", json!({})).unwrap_err();
    assert_eq!(refused.missing_right, Some(Right::ReadContent));
}

#[test]
#[should_panic(expected = "чтений с именем models.list два")]
fn two_readings_never_share_a_name() {
    recalling("models.keep", models::LIST);
}

#[test]
#[should_panic(expected = "названо не по своей службе")]
fn a_reading_is_named_after_its_service() {
    recalling("memory.keep", "sound.word");
}

/// Диск завис: о моделях отвечают тем, что помнят. Файл положили мимо программы — ответ на это скажет в следующий раз, а не заставит ждать.
#[test]
fn models_are_told_from_memory() {
    let mut bench = Bench::new();
    let state = |bench: &Bench| {
        let list = bench.reads(bench.owner, models::LIST, json!({})).unwrap();
        let mut list = list.as_array().unwrap().iter();
        let holder = list.find(|model| model["id"] == HOLDER).unwrap();
        holder["state"].clone()
    };
    assert_eq!(state(&bench), "absent");
    // Чтение попросило посмотреть ещё раз, а смотритель своего взгляда не бросает и уходя: дочитай он после того, как файл положат, ответ был бы от него.
    let known = bench.engine.known_models().clone();
    let deadline = Instant::now() + PATIENCE;
    while !known.is_looked_through() {
        assert!(Instant::now() < deadline, "диск так и не посмотрели");
        std::thread::sleep(Duration::from_millis(1));
    }
    drop(bench.engine.works.lookout.take());
    bench.models.put(HOLDER, Presence::Ready);
    assert_eq!(state(&bench), "absent", "за ответом ходили на диск");
    bench.engine.look_at_models();
    assert_eq!(state(&bench), "ready");
}

#[test]
fn a_file_put_by_hand_is_seen_by_the_next_reading() {
    let bench = Bench::new();
    let is_ready = || {
        let list = bench.reads(bench.owner, models::LIST, json!({})).unwrap();
        let mut list = list.as_array().unwrap().iter();
        list.any(|model| model["id"] == HOLDER && model["state"] == "ready")
    };
    assert!(!is_ready());
    bench.models.put(HOLDER, Presence::Ready);
    let deadline = Instant::now() + PATIENCE;
    while !is_ready() {
        assert!(Instant::now() < deadline, "диск так и не посмотрели");
        std::thread::sleep(Duration::from_millis(1));
    }
}
