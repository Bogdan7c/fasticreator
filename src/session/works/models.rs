//! `models.fetch`: скачивает модели нейросетей, и `models.list`: какие бывают и какие уже здесь.
//!
//! Сама программа ничего не качает: просит человек или чужая программа с правом выходить в сеть. Проекта это не касается, и скачанное
//! остаётся, какой бы ни открыли. Второй заказ того же не качает дважды: дождётся первого и увидит, что всё на месте.
use super::{
    craft::{Asking, Craft, Described, Inputs, Made, Occupation, Ordered},
    underway::Underway,
};
use crate::{
    engine::models::ModelLibrary,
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

/// Эту модель качают здесь. Живёт она у самого скачивания, а не у работы, которая его начала: отменённое уходит с диска и из сети не сразу,
/// и пока оно там, вторая работа получила бы отказ, хотя ей хватило бы подождать.
struct Taken {
    model: String,
    all: Arc<Mutex<HashSet<String>>>,
    /// Кто ждал эту модель, тому пора взглянуть.
    waker: Waker,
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
        self.waker.wake();
    }
}

impl Fetch {
    /// `None` — модель уже качают.
    fn take(&self, model: &Model, waker: Waker) -> Option<Taken> {
        let mut all = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert(model.id.clone()).then(|| Taken {
            model: model.id.clone(),
            all: Arc::clone(&self.taken),
            waker,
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

    fn make(&self, errand: &FetchErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        for model in &errand.models {
            self.fetch(model, &errand.models, underway)?;
        }
        let here: Vec<&str> = errand
            .models
            .iter()
            .map(|model| model.id.as_str())
            .collect();
        Ok(Made::Told(Map::from_iter([(
            "models".to_owned(),
            json!(here),
        )])))
    }
}

impl Fetch {
    /// Доводит одну модель до готовности. Качает её свой поток, а этот спит, пока тому нечего сказать.
    fn fetch(&self, model: &Model, all: &[Model], underway: &Underway<'_>) -> Result<(), Refusal> {
        let library = &*underway.tools().models;
        let is_here = || library.presence(model) == Presence::Ready;
        let taken = loop {
            if is_here() {
                return Ok(());
            }
            if underway.should_stop() {
                return Err(left());
            }
            if let Some(taken) = self.take(model, underway.waker()) {
                break taken;
            }
            // Чужое скачивание тоже видно по диску.
            tell(underway, all, None);
            underway.wait_for_news();
        };
        // Место освободится, когда скачивание бросит своего звонаря: раньше его поток с диска не ушёл.
        let download = library.download(model, Box::new(move || taken.tell()));
        let download = download.map_err(|error| not_fetched(model, &error))?;
        while !underway.should_stop() {
            if let Some(outcome) = download.poll() {
                outcome.map_err(|error| not_fetched(model, &error))?;
                // Скачали, а на диске её нет: второй раз подряд за то же не берутся.
                return is_here().then_some(()).ok_or_else(|| {
                    failed(reasons::MODEL_NOT_STORED).with("model", model.id.as_str())
                });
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
    let library = &*underway.tools().models;
    let done = all.iter().map(|model| match here {
        Some((own, done)) if own.id == model.id => done,
        _ => model.bytes().saturating_sub(library.missing(model)),
    });
    let (done, total) = (done.sum::<u64>(), all.iter().map(Model::bytes).sum::<u64>());
    underway.report((done as f64 / total.max(1) as f64) as f32);
}

/// Велели остановиться. Почему, ядро знает само.
fn left() -> Refusal {
    Refusal::new(RefusalCode::Cancelled)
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

pub(super) fn list(library: &dyn ModelLibrary) -> Value {
    let models = library.catalogue().all().map(|(own, model)| {
        let state = match library.presence(model) {
            Presence::Absent => "absent",
            Presence::Partial { .. } => "partial",
            Presence::Ready => "ready",
        };
        let mut told = told_of(model);
        told["about"] = json!(model.about);
        told["purpose"] = json!(purpose(own));
        told["state"] = json!(state);
        told["missing_bytes"] = json!(library.missing(model));
        told
    });
    models.collect()
}
