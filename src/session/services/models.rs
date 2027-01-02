//! `models.fetch`: скачивает модели нейросетей, и `models.list`: какие бывают и какие уже здесь.
//!
//! Сама программа ничего не качает: просит человек или чужая программа с правом выходить в сеть. Проекта это не касается, и скачанное
//! остаётся, какой бы ни открыли. Второй заказ того же не качает дважды: дождётся первого и увидит, что всё на месте.
use crate::model::{knowledge::Knowledge, project::Project};
use crate::session::works::{
    craft::{
        About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife, Telling,
    },
    drafts::Ready,
    known_models::{KnownModels, ModelState},
    model_draft::not_fetched,
    tools::Memory,
    turns::{Turn, Turns},
    underway::{Underway, left},
};
use kernel::{Reading, ReadingAsked, reasons};
use model_store::{Model, Presence, Purpose, Terms};
use protocol::{ActsOn, HistoryEffect, Priority, Refusal, RefusalCode, Right, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{sync::Arc, time::Duration};

pub const FETCH: &str = "models.fetch";
pub const LIST: &str = "models.list";
/// Как часто смотреть, чего ждёт молчащее скачивание: сети или зависшего диска. Заметно реже секунды, а это самый короткий предел молчания.
const LOOKS_EVERY: Duration = Duration::from_millis(200);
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
    turns: Turns,
}

/// Эту модель качают здесь. Держат это и само скачивание, и готовое, которое ещё не на месте: отменённое уходит с диска и из сети не сразу, и пока
/// оно там, вторая работа получила бы отказ, хотя ей хватило бы подождать.
struct Taken {
    turn: Turn,
    /// Сколько скачано, после ушедшего известно только диску.
    known: KnownModels,
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.known.ask_to_look();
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
            doing: "Downloading neural networks",
            occupation: Occupation::Downloads,
            signs: SignsOfLife::Given,
            about: About::Beside,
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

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
        // Последнюю ставит сам образец, вместе с концом работы. Качать было нечего — и ставить нечего.
        Ok(Made::told(told).with_files(last))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![listed()]
    }

    fn read(&self, _: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        Ok(Reading {
            items: list(&memory.models),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        {
            use crate::{
                engine::models::{ModelLibrary as _, fake::FakeModels},
                session::works::{
                    ModelShelf,
                    proof::{Stage, midst::Files},
                },
            };
            let models = FakeModels::default();
            models.brings_at_once();
            let wanted = models.catalogue().tracking[0].clone();
            let trial = Stage::beside(json!(FetchInput::of([&wanted])), |stage| {
                stage.tools.models = ModelShelf::new(std::sync::Arc::new(models));
            });
            trial.reading(Files::None("скачивает модели в папку программы"))
        }
    }
}

impl Fetch {
    /// Скачивает одну модель. Делает это её свой поток, а этот спит, пока тому нечего сказать. `None` — она уже на месте.
    fn fetch(
        &self,
        model: &Model,
        all: &[Model],
        underway: &Underway<'_>,
    ) -> Result<Option<Ready>, Refusal> {
        let shelf = &underway.tools().models;
        let tell_of = |done| tell(underway, all, Some((model, done)));
        let turn = self.turns.wait_for(&model.id, underway, tell_of)?;
        // На диск идут, когда очередь дошла: пока качает другой, там всё равно ничего не решить.
        if shelf.look_at(model) == Presence::Ready {
            return Ok(None);
        }
        let taken = Arc::new(Taken {
            turn,
            known: shelf.known().clone(),
        });
        // Очередь отпустят, когда скачивание бросит своего звонаря: раньше его поток с диска не ушёл.
        let bell = Arc::clone(&taken);
        let download = shelf.download(model, Box::new(move || bell.turn.wake()));
        let download = download.map_err(|error| not_fetched(model, &error))?;
        let mut has_news = true;
        while !underway.should_stop() {
            if let Some(outcome) = download.poll() {
                let fetched = outcome.map_err(|error| not_fetched(model, &error))?;
                return Ok(Some(shelf.ready(model, fetched, taken)));
            }
            if has_news {
                let done = download.done_bytes();
                taken.turn.tell(done);
                tell_of(done);
            } else if download.awaits_network() {
                // Долгое ожидание само не звонит. А зависший диск не звонит и сети не ждёт: о нём здесь молчат.
                underway.step();
            }
            has_news = underway.wait_for_news_within(LOOKS_EVERY);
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

/// Отказ службе, которой не хватает моделей: форма у него одна на всех, а причина — `reason` — своя. В `fetch` лежит готовый вход этого действия, в `bytes` — сколько
/// осталось скачать. Названы только те, которых на диске нет, а недокачанная весит столько, сколько в ней не хватает.
pub fn absent<'a>(
    reason: &str,
    models: impl IntoIterator<Item = &'a Model>,
    known: &KnownModels,
) -> Refusal {
    let models: Vec<_> = models
        .into_iter()
        .map(|model| (model, known.state(model)))
        .collect();
    let is_missing = |now: &ModelState| now.presence != Presence::Ready;
    // Пока писали отказ, могла встать и последняя. Тогда называют все: пустого входа не примут, а готового не качают.
    let are_all_here = models.iter().all(|(_, now)| !is_missing(now));
    let missing = models
        .iter()
        .filter(|(_, now)| are_all_here || is_missing(now));
    let fetch = FetchInput::of(missing.map(|(model, _)| *model));
    let bytes: u64 = models.iter().map(|(_, now)| now.missing).sum();
    Refusal::new(RefusalCode::NotAllowedHere)
        .because(reason)
        .with("fetch", json!(fetch))
        .with(BYTES, bytes)
}

/// Описание чтения `models.list`.
fn listed() -> Telling {
    let mut model = described_model();
    model["properties"]["about"] = json!({ "type": "string" });
    model["properties"]["purpose"] =
        json!({ "enum": ["speech", "words", "tracking", "surfaces", "matting"] });
    model["properties"]["state"] = json!({ "enum": ["absent", "partial", "ready"] });
    model["properties"]["missing_bytes"] =
        json!({ "type": "integer", "description": "Сколько ещё скачать." });
    Telling {
        id: LIST,
        summary: "Модели нейросетей: для чего каждая, чья лицензия, сколько весит и скачана ли. Первая для своего дела — та, которую \
                  редактор берёт сам.",
        input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        output: json!({ "type": "array", "items": model }),
        rights: &[Right::ReadTelemetry],
        acts_on: ActsOn::Whole,
        refusals: &[],
    }
}

/// То, что о моделях помнят. Заодно просят посмотреть на диск ещё раз: файлы могли положить или удалить мимо программы, и следующий ответ это уже скажет.
fn list(known: &KnownModels) -> Value {
    known.ask_to_look();
    let models = known.catalogue().all().map(|(own, model)| {
        let now = known.state(model);
        let state = match now.presence {
            Presence::Absent => "absent",
            Presence::Partial { .. } => "partial",
            Presence::Ready => "ready",
        };
        let mut told = told_of(model);
        told["about"] = json!(model.about);
        told["purpose"] = json!(purpose(own));
        told["state"] = json!(state);
        told["missing_bytes"] = json!(now.missing);
        told
    });
    models.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::models::fake::FakeModels, session::works::ModelShelf};
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Модель встаёт на место и пропадает, пока о ней рассказывают. Состояние и остаток — всегда об одном и том же миге: готовой нечего докачивать.
    #[test]
    fn a_ready_model_never_has_bytes_left() {
        let models = FakeModels::default();
        let shelf = ModelShelf::new(Arc::new(models.clone()));
        let model = shelf.known().catalogue().tracking[0].clone();
        let is_over = AtomicBool::new(false);
        std::thread::scope(|both| {
            both.spawn(|| {
                while !is_over.load(Ordering::Relaxed) {
                    for presence in [Presence::Ready, Presence::Absent] {
                        models.put(&model.id, presence);
                        shelf.look_at(&model);
                    }
                }
            });
            for _ in 0..3_000 {
                let told = list(shelf.known());
                let mut told = told.as_array().into_iter().flatten();
                let own = told.find(|own| own["id"] == model.id.as_str());
                let own = own.map(|own| (own["state"] == "ready", own["missing_bytes"] == 0));
                if own.is_none_or(|(is_ready, is_whole)| is_ready != is_whole) {
                    is_over.store(true, Ordering::Relaxed);
                    panic!("состояние и остаток о разном: {own:?}");
                }
            }
            is_over.store(true, Ordering::Relaxed);
        });
    }

    /// Чего не хватает, названо готовым входом: присланный как есть, он и докачивает. Скачанную не называют, а у начатой считают остаток.
    #[test]
    fn a_refusal_tells_how_to_get_the_missing_models() {
        let library = FakeModels::default();
        let shelf = ModelShelf::new(Arc::new(library.clone()));
        let known = shelf.known();
        let all = known.catalogue().all().map(|(_, model)| model.clone());
        let models: [Model; 3] = Vec::from_iter(all.take(3)).try_into().unwrap();
        let [first, second, third] = &models;
        library.put(&first.id, Presence::Ready);
        library.put(&second.id, Presence::Partial { bytes: 1_000 });
        shelf.look_at_all();
        let refusal = absent("some.model_absent", &models, known);
        assert_eq!(refusal.code, RefusalCode::NotAllowedHere);
        assert_eq!(refusal.reason.as_deref(), Some("some.model_absent"));
        let ids = json!([second.id, third.id]);
        assert_eq!(refusal.details["fetch"], json!({ "models": ids }));
        let left = second.bytes() - 1_000 + third.bytes();
        assert_eq!(refusal.details[BYTES], json!(left));
        let input: FetchInput = serde_json::from_value(refusal.details["fetch"].clone()).unwrap();
        assert_eq!(input.models, [second.id.clone(), third.id.clone()]);

        // Встала и последняя: вход всё равно не пуст, а качать уже нечего.
        for model in &models {
            library.put(&model.id, Presence::Ready);
        }
        shelf.look_at_all();
        let refusal = absent("some.model_absent", &models, known);
        assert_eq!(refusal.details[BYTES], json!(0));
        assert_eq!(
            refusal.details["fetch"]["models"].as_array().unwrap().len(),
            3
        );
    }
}
