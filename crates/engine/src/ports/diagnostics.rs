//! Чтения о самой программе: чёрный ящик, память видеокарты, кеш и физика.
//!
//! Ничего нового ради клиента не считают и не копят: каждый ответ собран из того, что уже есть, в его же потоке. Числа и
//! происшествия открывает право `read_telemetry`, сами записи — `read_deep`.
use super::{input, workshop::Workshop};
use crate::{
    black_box::{BlackBox, FragmentId, JournalQuestion, NoAnswer, When, Witness, subject_of},
    cache_care::{CacheKind, weigh_cache},
    cache_folder::cache_home,
    model::project::Place,
};
use kernel::{Host, Reading, Readings, WeakHost, reasons};
use protocol::{
    Capability, CapabilityKind, HistoryEffect, Page, Refusal, RefusalCode, Right, Value, VariantId,
};
use recorder::Scope;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    num::{NonZeroU32, NonZeroUsize},
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::Duration,
};
use trace::{Id, Level, Subsystem};

const STATUS: &str = "diagnostics.status";
const INCIDENTS: &str = "diagnostics.incidents";
const REPORT: &str = "diagnostics.report";
const JOURNAL: &str = "diagnostics.journal";
const EXPLAIN: &str = "diagnostics.explain";
const MEMORY: &str = "engine.memory";
const CACHE: &str = "engine.cache";
const PHYSICS: &str = "engine.physics";

/// Записей на странице, если клиент не сказал сколько.
const USUAL_ROWS: usize = 100;
/// Больше записей на одной странице не бывает: сообщение вышло бы на мегабайты, а продолжить можно с любого места.
const MOST_ROWS: usize = 1_000;
/// Столько последних секунд читают, если время не названо.
const USUAL_SECONDS: u32 = 10;

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReportInput {
    /// Номер из `diagnostics.incidents`.
    incident: u64,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct JournalInput {
    /// Сколько последних секунд читать. Не названо — десять.
    seconds: Option<NonZeroU32>,
    /// Вместо последних секунд — время вокруг этого происшествия.
    incident: Option<u64>,
    /// О ком записи: «frame:5», «plan:7», «job:3». Не назван — обо всём.
    about: Option<String>,
    relation: Relation,
    /// Подсистемы: «card», «playback», «physics». Пусто — любые.
    subsystems: Vec<String>,
    /// Имена меток: «playback.frame.late». Пусто — любые.
    names: Vec<String>,
    /// До какой подробности ответ обязан быть полным: «events», «telemetry», «frame_snapshot», «trace».
    depth: Option<String>,
}

/// Кем названный приходится записям.
#[derive(Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Relation {
    /// Записи прямо о нём.
    #[default]
    Itself,
    /// Он сам и всё, из-за чего он появился.
    Origins,
    /// Он сам и всё, что из него выросло.
    Consequences,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExplainInput {
    /// Кого объяснить: опоздавший кадр «frame:5», пересчитанный план «plan:7», работу «job:3».
    about: String,
    #[serde(default)]
    seconds: Option<NonZeroU32>,
    #[serde(default)]
    incident: Option<u64>,
}

/// Чтения движка: порт, которого ядро просит о них.
pub struct Diagnostics {
    /// Порт живёт внутри сессии, поэтому держать её сам не может.
    host: OnceLock<WeakHost>,
    workshop: Arc<dyn Workshop>,
    witness: Mutex<Option<Witness>>,
}

impl Diagnostics {
    pub fn new(workshop: Arc<dyn Workshop>) -> Self {
        Self {
            host: OnceLock::new(),
            workshop,
            witness: Mutex::default(),
        }
    }

    pub fn serve(&self, host: &Host) {
        // Второй сессии у порта не бывает.
        let _ = self.host.set(host.weak());
    }

    /// О каком чёрном ящике рассказывать: он появляется позже сессии. Держать его порт не станет.
    pub fn follow(&self, black_box: &BlackBox) {
        *self.known() = Some(black_box.witness());
    }

    fn known(&self) -> std::sync::MutexGuard<'_, Option<Witness>> {
        self.witness.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn witness(&self) -> Result<Witness, Refusal> {
        self.known().clone().ok_or_else(|| told(NoAnswer::IsOff))
    }

    fn status(&self) -> Result<Value, Refusal> {
        let status = self.witness()?.status().map_err(told)?;
        let is_recording = status.is_recording();
        let mut told = valued(&status);
        if let Some(told) = told.as_object_mut() {
            told.insert("is_recording".to_owned(), is_recording.into());
            // Происшествия читают отдельно, а где у человека лежит журнал, чужой программе знать незачем.
            told.remove("fragments");
            if let Some(disk) = told.get_mut("disk").and_then(Value::as_object_mut) {
                disk.remove("folder");
            }
        }
        Ok(told)
    }

    fn incidents(&self, page: Option<&Page>) -> Result<Reading, Refusal> {
        let incidents = self.witness()?.incidents().map_err(told)?;
        // Место названо самим происшествием: новые, появившиеся сверху, страницу не сдвигают.
        let start = match after(page)? {
            None => 0,
            Some(last) => {
                let place = incidents.iter().position(|own| own.id.0 == last);
                place.ok_or_else(|| told(NoAnswer::NoSuchIncident))? + 1
            }
        };
        let shown = &incidents[start..];
        let shown = &shown[..rows_of(page).get().min(shown.len())];
        let is_all = start + shown.len() == incidents.len();
        let last = shown.last().filter(|_| !is_all);
        Ok(Reading {
            items: valued(&shown),
            next: last.map(|own| own.id.0.to_string()),
        })
    }

    fn report(&self, input: &ReportInput) -> Result<Value, Refusal> {
        let witness = self.witness()?;
        let id = FragmentId(input.incident);
        let fired = witness.fired(id).map_err(told)?;
        let story = witness.story(When::Around(id)).map_err(told)?;
        let mut incidents = witness.incidents().map_err(told)?.into_iter();
        let about = subject_of(&story, fired);
        Ok(json!({
            "incident": valued(&incidents.find(|own| own.id == id)),
            "program": {
                "version": env!("CARGO_PKG_VERSION"),
                "os": std::env::consts::OS,
                "processor": std::env::consts::ARCH,
            },
            "period": valued(&story.period()),
            "records": story.entries().len(),
            "losses": valued(&story.losses()),
            "explanation": about.map(|about| valued(&story.explain(about))),
        }))
    }

    fn journal(&self, input: &JournalInput, page: Option<&Page>) -> Result<Reading, Refusal> {
        let scope = match (&input.about, input.relation) {
            (None, _) => Scope::Everything,
            (Some(about), Relation::Itself) => Scope::About(subject(about)?),
            (Some(about), Relation::Origins) => Scope::OriginsOf(subject(about)?),
            (Some(about), Relation::Consequences) => Scope::ConsequencesOf(subject(about)?),
        };
        let subsystems = input.subsystems.iter().map(|name| {
            Subsystem::named(name).ok_or_else(|| {
                unknown_name("subsystems", Subsystem::ALL.iter().map(|own| own.name()))
            })
        });
        let depth = match &input.depth {
            None => Level::Events,
            Some(name) => Level::named(name)
                .ok_or_else(|| unknown_name("depth", Level::ALL.iter().map(|own| own.name())))?,
        };
        let question = JournalQuestion {
            when: when(input.seconds, input.incident)?,
            scope,
            subsystems: subsystems.collect::<Result<_, _>>()?,
            names: input.names.clone(),
            depth,
            after: match page.and_then(|page| page.after.as_deref()) {
                None => None,
                Some(place) => Some(serde_json::from_str(place).map_err(|_| broken_page())?),
            },
            most: rows_of(page),
        };
        let story = self.witness()?.story(question.when).map_err(told)?;
        let answer = story.answer(&question.query());
        let next = answer.next.map(|place| valued(&place).to_string());
        let mut items = valued(&answer);
        if let Some(items) = items.as_object_mut() {
            // Продолжение у всех страниц лежит на одном месте: рядом с ними.
            items.remove("next");
        }
        Ok(Reading { items, next })
    }

    fn explain(&self, input: &ExplainInput) -> Result<Value, Refusal> {
        let about = subject(&input.about)?;
        let when = when(input.seconds, input.incident)?;
        let story = self.witness()?.story(when).map_err(told)?;
        let explanation = story.explain(about);
        let is_certain = explanation.is_certain();
        let mut told = valued(&explanation);
        if let Some(told) = told.as_object_mut() {
            told.insert("is_certain".to_owned(), is_certain.into());
        }
        Ok(told)
    }

    fn memory(&self) -> Result<Value, Refusal> {
        let report = self.workshop.kit()?.gpu.memory();
        let purposes = gpu::Purpose::ALL.iter();
        let used = purposes.map(|purpose| {
            (
                format!("{purpose:?}").to_lowercase(),
                report.used(*purpose).into(),
            )
        });
        Ok(json!({
            "used_bytes": used.collect::<serde_json::Map<String, Value>>(),
            "total_bytes": report.total(),
            "allowance": report.allowance.map(|own| json!({
                "budget_bytes": own.budget,
                "taken_bytes": own.used,
            })),
        }))
    }

    /// Докуда посчитана физика главного монтажа. Знает это программа, которая его показывает.
    fn physics(&self) -> Result<Value, Refusal> {
        let host = self.host.get().and_then(WeakHost::upgrade);
        let host = host.ok_or_else(|| Refusal::new(RefusalCode::Unavailable))?;
        let frozen = host.frozen(VariantId(1))?;
        let seen = frozen.document.seen_from(Place::MAIN, &frozen.knowledge);
        let seen = seen.map_err(|gone| Refusal::from(operations::fault_of_place(gone)))?;
        let bodies = frozen.knowledge.bodies_of(&seen);
        let readiness = bodies.and_then(|bodies| bodies.readiness());
        Ok(json!({
            "is_counted_here": bodies.is_some(),
            "readiness": readiness.map(|own| json!({
                "starts_s": own.start.as_secs_f64(),
                "ready_until_s": own.ready.as_secs_f64(),
                "ends_s": own.end.as_secs_f64(),
            })),
            "revision": frozen.revision,
        }))
    }
}

/// Сколько весит каждая полка кеша.
fn cache() -> Value {
    let usage = weigh_cache(cache_home());
    let kinds = CacheKind::ALL.iter().zip(usage.0);
    let bytes = kinds.map(|(kind, bytes)| (kind.folder().to_owned(), bytes.into()));
    json!({
        "bytes": bytes.collect::<serde_json::Map<String, Value>>(),
        "total_bytes": usage.whole(),
    })
}

impl Readings for Diagnostics {
    fn list(&self) -> Vec<Capability> {
        let telemetry = |id, summary, input| described(id, summary, input, Right::ReadTelemetry);
        let deep = |id, summary, input| described(id, summary, input, Right::ReadDeep);
        let nothing = input::schema_of::<Nothing>;
        vec![
            telemetry(
                STATUS,
                "Состояние чёрного ящика: сколько помнит, сколько весит, что потеряно и чего он не знает.",
                nothing(),
            ),
            telemetry(
                INCIDENTS,
                "Что пошло не так: заминки, опоздавшие кадры, сбои. Новые сверху, с причиной, если она видна.",
                nothing(),
            ),
            telemetry(
                MEMORY,
                "Видеопамять по назначению и сколько её готова дать система.",
                nothing(),
            ),
            telemetry(
                CACHE,
                "Сколько весит каждая полка кеша на диске.",
                nothing(),
            ),
            telemetry(
                PHYSICS,
                "Докуда посчитана физика главного монтажа.",
                nothing(),
            ),
            deep(
                REPORT,
                "Отчёт об одном происшествии: что случилось, потери записи и разбор причины. Сами записи — в \
                 diagnostics.journal с тем же номером.",
                input::schema_of::<ReportInput>(),
            ),
            deep(
                JOURNAL,
                "Записи журнала страницами. Ответ говорит, полон ли он и чего в нём не хватает.",
                input::schema_of::<JournalInput>(),
            ),
            deep(
                EXPLAIN,
                "Почему это случилось: какие отрезки среди причин держали дольше всего и из-за чего пересчитали.",
                input::schema_of::<ExplainInput>(),
            ),
        ]
    }

    fn ready(&self, query: &str) -> Result<(), Refusal> {
        match query {
            MEMORY => self.workshop.ready(),
            CACHE | PHYSICS => Ok(()),
            _ if self.witness()?.is_on() => Ok(()),
            _ => Err(told(NoAnswer::IsOff)),
        }
    }

    fn read(&self, query: &str, input: &Value, page: Option<&Page>) -> Result<Reading, Refusal> {
        let whole = |items: Value| Reading { items, next: None };
        let bare = || input::read::<Nothing>(input);
        match query {
            STATUS => bare().and_then(|_| self.status()).map(whole),
            INCIDENTS => bare().and_then(|_| self.incidents(page)),
            REPORT => self.report(&input::read(input)?).map(whole),
            JOURNAL => self.journal(&input::read(input)?, page),
            EXPLAIN => self.explain(&input::read(input)?).map(whole),
            MEMORY => bare().and_then(|_| self.memory()).map(whole),
            CACHE => bare().map(|_| whole(cache())),
            PHYSICS => bare().and_then(|_| self.physics()).map(whole),
            other => Err(Refusal::new(RefusalCode::UnknownOperation).with("got", other)),
        }
    }
}

fn described(id: &str, summary: &str, input: Value, right: Right) -> Capability {
    let of_black_box = id.starts_with("diagnostics.");
    let refusals: &[&str] = match id {
        MEMORY => &[reasons::CARD_NOT_OPENED],
        REPORT | JOURNAL | EXPLAIN => &[
            reasons::RECORDING_OFF,
            reasons::INCIDENT_GONE,
            reasons::INCIDENT_STILL_RECORDING,
            reasons::INCIDENT_ON_DISK,
        ],
        _ if of_black_box => &[reasons::RECORDING_OFF],
        _ => &[],
    };
    Capability {
        id: id.to_owned(),
        kind: CapabilityKind::Query,
        summary: summary.to_owned(),
        input,
        output: json!({ "type": if id == INCIDENTS { "array" } else { "object" } }),
        rights: vec![right],
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: refusals.iter().map(|name| (*name).to_owned()).collect(),
    }
}

fn when(seconds: Option<NonZeroU32>, incident: Option<u64>) -> Result<When, Refusal> {
    match (seconds, incident) {
        // Два времени сразу: которое из них имели в виду, гадать не станем.
        (Some(_), Some(_)) => Err(malformed("incident")),
        (_, Some(incident)) => Ok(When::Around(FragmentId(incident))),
        (seconds, None) => {
            let seconds = seconds.map_or(USUAL_SECONDS, NonZeroU32::get);
            Ok(When::Last(Duration::from_secs(seconds.into())))
        }
    }
}

fn subject(text: &str) -> Result<Id, Refusal> {
    text.parse().map_err(|_| malformed("about"))
}

fn malformed(field: &str) -> Refusal {
    Refusal::new(RefusalCode::Malformed)
        .because(reasons::MESSAGE_MALFORMED)
        .in_field(field)
}

fn unknown_name(field: &str, known: impl Iterator<Item = &'static str>) -> Refusal {
    malformed(field).with("known", known.collect::<Vec<_>>())
}

fn broken_page() -> Refusal {
    malformed("after")
}

fn after(page: Option<&Page>) -> Result<Option<u64>, Refusal> {
    let place = page.and_then(|page| page.after.as_deref());
    let place = place.map(|place| place.parse().map_err(|_| broken_page()));
    place.transpose()
}

fn rows_of(page: Option<&Page>) -> NonZeroUsize {
    let most = page.map_or(USUAL_ROWS, |page| page.most as usize);
    NonZeroUsize::new(most.min(MOST_ROWS)).unwrap_or(NonZeroUsize::MIN)
}

fn told(why: NoAnswer) -> Refusal {
    let (code, reason) = match why {
        NoAnswer::IsOff => (RefusalCode::Unavailable, reasons::RECORDING_OFF),
        NoAnswer::NoSuchIncident => (RefusalCode::NotFound, reasons::INCIDENT_GONE),
        NoAnswer::StillRecording => (RefusalCode::NotReady, reasons::INCIDENT_STILL_RECORDING),
        NoAnswer::OnDiskOnly => (RefusalCode::Unavailable, reasons::INCIDENT_ON_DISK),
    };
    Refusal::new(code).because(reason)
}

/// Числа и имена чёрного ящика в значение переводятся всегда: ключей не-строк в них нет.
fn valued(answer: &impl Serialize) -> Value {
    serde_json::to_value(answer).unwrap_or_default()
}
