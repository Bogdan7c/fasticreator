//! `models.fetch`: скачивает модели нейросетей, и `models.list`: какие бывают и какие уже здесь.
//!
//! Сама программа ничего не качает: просит человек или чужая программа с правом выходить в сеть. Проекта это не касается, и скачанное
//! остаётся, какой бы ни открыли. Второй заказ того же не качает дважды: дождётся первого и увидит, что всё на месте.
use super::{
    craft::{Asking, Craft, Described, Files, Inputs, Made, Occupation, Ordered},
    drafts::Draft,
    known_models::{KnownModels, ModelShelf},
    underway::{Underway, left},
};
use crate::{
    engine::models::FetchedModel,
    model::{knowledge::Knowledge, project::Project},
};
use kernel::{Waker, reasons};
use model_store::{Model, Presence, Purpose, StoreError, Terms};
use protocol::{
    ActsOn, Capability, CapabilityKind, HistoryEffect, Priority, Refusal, RefusalCode, Right, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, PoisonError},
};

pub const FETCH: &str = "models.fetch";
pub const LIST: &str = "models.list";
/// Под каким именем в ответе лежит, сколько всё это весит вместе.
pub const BYTES: &str = "bytes";

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FetchInput {
    /// Имена моделей из `models.list`. Одна работа на все: докачает то, чего не хватает.
    #[schemars(length(min = 1))]
    models: Vec<String>,
}

impl FetchInput {
    /// Та же просьба от своего кода.
    pub fn of<'a>(models: impl IntoIterator<Item = &'a Model>) -> Self {
        let models = models.into_iter().map(|model| model.id.clone());
        Self {
            models: models.collect(),
        }
    }
}

pub struct FetchErrand {
    models: Vec<Model>,
}

/// Скачивания одного запуска. Дважды одну модель не качают: второй заказ ждёт первого.
#[derive(Default)]
pub(super) struct Fetch {
    /// Модели, за которыми уже кто-то ходит.
    taken: Arc<Mutex<HashSet<String>>>,
}

/// Эту модель качают здесь. Держат это и само скачивание, и готовое, которое ещё не на месте: отменённое уходит с диска и из сети не сразу, и пока
/// оно там, вторая работа получила бы отказ, хотя ей хватило бы подождать.
struct Taken {
    model: String,
    all: Arc<Mutex<HashSet<String>>>,
    /// Кто ждал эту модель, тому пора взглянуть.
    waker: Waker,
    /// Сколько скачано, после ушедшего известно только диску.
    known: KnownModels,
}

impl Taken {
    /// У скачивания есть новости.
    fn tell(&self) {
        self.waker.wake();
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        {
            let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
            all.remove(&self.model);
        }
        self.known.ask_to_look();
        self.waker.wake();
    }
}

/// Скачанная модель, которой осталось занять своё место. Брошенная остаётся недокачанной, и в другой раз её только сверят.
struct FetchedDraft {
    model: Model,
    fetched: Box<dyn FetchedModel>,
    shelf: ModelShelf,
    _taken: Arc<Taken>,
}

impl Draft for FetchedDraft {
    fn publish(self: Box<Self>) -> Result<(), Refusal> {
        let Self {
            model,
            fetched,
            shelf,
            _taken,
        } = *self;
        fetched
            .publish()
            .map_err(|error| not_fetched(&model, &error))?;
        // Все узнают о ней раньше, чем о конце работы.
        if shelf.look_at(&model) == Presence::Ready {
            return Ok(());
        }
        Err(failed(reasons::MODEL_NOT_STORED).with("model", model.id.as_str()))
    }
}

impl Fetch {
    /// `None` — модель уже качают.
    fn take(&self, model: &Model, underway: &Underway<'_>) -> Option<Arc<Taken>> {
        let mut all = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert(model.id.clone()).then(|| {
            Arc::new(Taken {
                model: model.id.clone(),
                all: Arc::clone(&self.taken),
                waker: underway.waker(),
                known: underway.tools().models.known().clone(),
            })
        })
    }
}

impl Craft for Fetch {
    type Input = FetchInput;
    type Errand = FetchErrand;

    fn described(&self) -> Described {
        Described {
            id: FETCH,
            summary: "Скачивает модели нейросетей на этот компьютер и сверяет их. Прерванное продолжается с того же места. Лицензию каждой \
                      ответ называет сразу: non_commercial значит, что на сделанном с этой моделью зарабатывать нельзя.",
            occupation: Occupation::Downloads,
            rights: &[Right::Network],
            // Модели общие на все проекты.
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::from_iter([
                (
                    "models".to_owned(),
                    json!({ "type": "array", "items": described_model() }),
                ),
                (
                    BYTES.to_owned(),
                    json!({ "type": "integer", "description": "Сколько они весят вместе. Доля работы — доля от этого." }),
                ),
            ]),
            refusals: &[
                reasons::MODEL_UNKNOWN,
                reasons::MODEL_NETWORK,
                reasons::MODEL_DAMAGED,
                reasons::MODEL_NO_SPACE,
                reasons::MODEL_BUSY,
                reasons::MODEL_NOT_STORED,
            ],
        }
    }

    fn order(
        &self,
        input: FetchInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<FetchErrand>, Refusal> {
        let mut models: Vec<Model> = Vec::new();
        for id in &input.models {
            let known = asking.models.all();
            let known = known.map(|(_, model)| model).find(|model| model.id == *id);
            let known = known.ok_or_else(|| {
                let unknown = Refusal::new(RefusalCode::NotFound).because(reasons::MODEL_UNKNOWN);
                unknown.in_field("models").with("got", id.as_str())
            })?;
            if !models.contains(known) {
                models.push(known.clone());
            }
        }
        if models.is_empty() {
            return Err(Refusal::new(RefusalCode::Malformed)
                .because(reasons::MODEL_UNKNOWN)
                .in_field("models"));
        }
        let told: Vec<Value> = models.iter().map(told_of).collect();
        let bytes: u64 = models.iter().map(Model::bytes).sum();
        Ok(Ordered {
            errand: FetchErrand { models },
            about: None,
            answer: Map::from_iter([
                ("models".to_owned(), json!(told)),
                (BYTES.to_owned(), json!(bytes)),
            ]),
            priority: Priority::Interactive,
        })
    }

    fn inputs(&self, _: &FetchErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("модели одни на все проекты")
    }

    /// Модели встают на место по одной: первой можно пользоваться, пока качается вторая.
    fn make(&self, errand: &FetchErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let mut last = None;
        for (number, model) in errand.models.iter().enumerate() {
            let draft = self.fetch(model, &errand.models, underway)?;
            if number + 1 < errand.models.len() {
                underway.publish(Vec::from_iter(draft))?;
            } else {
                last = draft;
            }
        }
        let here = errand.models.iter().map(|model| model.id.as_str());
        let here: Vec<&str> = here.collect();
        let told = Map::from_iter([("models".to_owned(), json!(here))]);
        Ok(match last {
            Some(draft) => Made::Files(Files {
                drafts: vec![draft],
                told,
            }),
            // Качать было нечего.
            None => Made::Told(told),
        })
    }
}

impl Fetch {
    /// Скачивает одну модель. Делает это её свой поток, а этот спит, пока тому нечего сказать. `None` — она уже на месте.
    fn fetch(
        &self,
        model: &Model,
        all: &[Model],
        underway: &Underway<'_>,
    ) -> Result<Option<Box<dyn Draft>>, Refusal> {
        let shelf = &underway.tools().models;
        let taken = loop {
            if underway.should_stop() {
                return Err(left());
            }
            if shelf.look_at(model) == Presence::Ready {
                return Ok(None);
            }
            if let Some(taken) = self.take(model, underway) {
                break taken;
            }
            // Чужое скачивание тоже видно по диску.
            tell(underway, all, None);
            underway.wait_for_news();
        };
        // Место освободится, когда скачивание бросит своего звонаря: раньше его поток с диска не ушёл.
        let bell = Arc::clone(&taken);
        let download = shelf.download(model, Box::new(move || bell.tell()));
        let download = download.map_err(|error| not_fetched(model, &error))?;
        while !underway.should_stop() {
            if let Some(outcome) = download.poll() {
                let fetched = outcome.map_err(|error| not_fetched(model, &error))?;
                return Ok(Some(Box::new(FetchedDraft {
                    model: model.clone(),
                    fetched,
                    shelf: shelf.clone(),
                    _taken: taken,
                })));
            }
            tell(underway, all, Some((model, download.done_bytes())));
            underway.wait_for_news();
        }
        // Брошенное скачивание останавливается само, скачанное остаётся на диске.
        Err(left())
    }
}

/// Доля от всего, за чем пошли: для заказчика это одно скачивание. `here` — модель, о которой скачавший знает точнее диска.
fn tell(underway: &Underway<'_>, all: &[Model], here: Option<(&Model, u64)>) {
    let shelf = &underway.tools().models;
    let done = all.iter().map(|model| match here {
        Some((own, done)) if own.id == model.id => done,
        _ => model.bytes().saturating_sub(shelf.known().missing(model)),
    });
    let (done, total) = (done.sum::<u64>(), all.iter().map(Model::bytes).sum::<u64>());
    underway.report((done as f64 / total.max(1) as f64) as f32);
}

fn failed(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::Failed).because(reason)
}

/// Слова системы с путями остаются владельцу, а заказчику — вид беды и числа.
fn not_fetched(model: &Model, error: &StoreError) -> Refusal {
    eprintln!("Модель {} не скачана: {error}", model.id);
    let refusal = match error {
        StoreError::Network { .. } => failed(reasons::MODEL_NETWORK),
        StoreError::Damaged(_) => failed(reasons::MODEL_DAMAGED),
        StoreError::NoSpace { needed, free } => failed(reasons::MODEL_NO_SPACE)
            .with("needed", *needed)
            .with("free", *free),
        StoreError::Busy => failed(reasons::MODEL_BUSY),
        StoreError::Crashed => failed(reasons::CRASHED),
        StoreError::Disk { source, .. } => {
            failed(reasons::MODEL_NOT_STORED).with("why", source.kind().to_string())
        }
    };
    refusal.with("model", model.id.as_str())
}

/// Что о модели надо знать, прежде чем её качать.
fn told_of(model: &Model) -> Value {
    json!({
        "id": model.id,
        "name": model.name,
        "license": model.license,
        "terms": terms(model.terms),
        BYTES: model.bytes(),
    })
}

const fn terms(terms: Terms) -> &'static str {
    match terms {
        Terms::AnyUse => "any_use",
        Terms::NonCommercial => "non_commercial",
    }
}

const fn purpose(purpose: Purpose) -> &'static str {
    match purpose {
        Purpose::Speech => "speech",
        Purpose::Words => "words",
        Purpose::Tracking => "tracking",
        Purpose::Surfaces => "surfaces",
        Purpose::Matting => "matting",
    }
}

fn described_model() -> Value {
    json!({
        "type": "object",
        "properties": {
            "id": { "type": "string" },
            "name": { "type": "string" },
            "license": { "type": "string" },
            "terms": { "enum": ["any_use", "non_commercial"] },
            BYTES: { "type": "integer" },
        },
    })
}

/// Описание чтения `models.list`.
pub(super) fn listed() -> Capability {
    let mut model = described_model();
    model["properties"]["about"] = json!({ "type": "string" });
    model["properties"]["purpose"] =
        json!({ "enum": ["speech", "words", "tracking", "surfaces", "matting"] });
    model["properties"]["state"] = json!({ "enum": ["absent", "partial", "ready"] });
    model["properties"]["missing_bytes"] =
        json!({ "type": "integer", "description": "Сколько ещё скачать." });
    Capability {
        id: LIST.to_owned(),
        kind: CapabilityKind::Query,
        summary: "Модели нейросетей: для чего каждая, чья лицензия, сколько весит и скачана ли. Первая для своего дела — та, которую \
                  редактор берёт сам."
            .to_owned(),
        input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        output: json!({ "type": "array", "items": model }),
        rights: vec![Right::ReadTelemetry],
        acts_on: ActsOn::Whole,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: Vec::new(),
    }
}

/// Спрашивает чужая программа, в своём потоке, поэтому на диск за ответом можно и сходить.
pub(super) fn list(shelf: &ModelShelf) -> Value {
    shelf.look_at_all();
    let known = shelf.known();
    let models = known.catalogue().all().map(|(own, model)| {
        let state = match known.presence(model) {
            Presence::Absent => "absent",
            Presence::Partial { .. } => "partial",
            Presence::Ready => "ready",
        };
        let mut told = told_of(model);
        told["about"] = json!(model.about);
        told["purpose"] = json!(purpose(own));
        told["state"] = json!(state);
        told["missing_bytes"] = json!(known.missing(model));
        told
    });
    models.collect()
}
