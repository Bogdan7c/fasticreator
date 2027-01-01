//! Чтения о самой программе: чёрный ящик, память видеокарты, кеш и физика.
//!
//! Ничего нового ради клиента не считают и не копят: каждый ответ собран из того, что уже есть, в его же потоке. Числа и
//! происшествия открывает право `read_telemetry`, сами записи — `read_deep`.
use super::{
    answers,
    captures::{self, CAPTURES},
    chains::{self, CHAIN},
    input,
    reports::{self, CONTENTS},
    workshop::Workshop,
};
use crate::{
    black_box::{BlackBox, FragmentId, JournalQuestion, NoAnswer, When, Witness, subject_of},
    cache_care::{CacheKind, weigh_cache},
    cache_folder::cache_home,
    model::{ids::ClipId, physics::Recount, project::Place, time::Time},
};
use kernel::{Acted, Actions, Asked, Frozen, Reading, ReadingAsked, Readings, reasons};
use operations::{Access, wire::ids::Numbered as _};
use protocol::{
    ActsOn, Capability, CapabilityKind, ClientId, HistoryEffect, OperationId, Page, Refusal,
    RefusalCode, Right, Value,
};
use recorder::{Period, Scope};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    num::{NonZeroU32, NonZeroUsize},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use trace::{Id, Level, Moment, Subsystem};

const STATUS: &str = "diagnostics.status";
const INCIDENTS: &str = "diagnostics.incidents";
const REPORT: &str = "diagnostics.report";
const JOURNAL: &str = "diagnostics.journal";
const EXPLAIN: &str = "diagnostics.explain";
const MEMORY: &str = "engine.memory";
const CACHE: &str = "engine.cache";
const PHYSICS: &str = "engine.physics";

/// Сколько рассказывать за раз.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TellingLimits {
    /// Записей на странице, если клиент не сказал сколько.
    pub rows: NonZeroUsize,
    /// Больше на одной странице не бывает: продолжить можно с любого места, а сообщение не бесконечно.
    pub most_rows: NonZeroUsize,
    /// Столько последних секунд читают, если время не названо.
    pub seconds: NonZeroU32,
}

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
    /// Вместо номера — своя операция тем именем, под которым вы её прислали.
    operation: Option<String>,
    relation: Relation,
    /// Только записи этой ветки проекта: о её версиях и обо всём, что из них выросло.
    branch: Option<u64>,
    /// Только этот промежуток, наносекундами на часах журнала: на них стоят времена всех ответов.
    from_ns: Option<i64>,
    to_ns: Option<i64>,
    /// Подсистемы: «card», «playback», «physics». Пусто — любые.
    subsystems: Vec<String>,
    /// Имена меток: «playback.frame.late». Пусто — любые.
    names: Vec<String>,
    /// До какой подробности ответ обязан быть полным: «events», «telemetry», «frame_snapshot», «trace».
    depth: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChainInput {
    /// С кого начать: «operation:77», «revision:12», «frame:5», «job:3».
    #[serde(default)]
    about: Option<String>,
    /// Вместо номера — своя операция тем именем, под которым вы её прислали.
    #[serde(default)]
    operation: Option<String>,
    #[serde(default)]
    seconds: Option<NonZeroU32>,
    #[serde(default)]
    incident: Option<u64>,
}

/// О ком спрашивают: номером из журнала или именем своей операции.
fn asked_about(
    client: ClientId,
    about: Option<&String>,
    operation: Option<&String>,
) -> Result<Option<Id>, Refusal> {
    match (about, operation) {
        // Двое сразу: о ком из них спросили, гадать не станем.
        (Some(_), Some(_)) => Err(malformed("operation")),
        (Some(about), None) => subject(about).map(Some),
        (None, Some(key)) => {
            let key = OperationId::new(key).map_err(|_| malformed("operation"))?;
            Ok(Some(kernel::operation_number(client, &key).into()))
        }
        (None, None) => Ok(None),
    }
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
    workshop: Arc<dyn Workshop>,
    limits: TellingLimits,
    witness: Mutex<Option<Witness>>,
}

impl Diagnostics {
    pub fn new(workshop: Arc<dyn Workshop>, limits: TellingLimits) -> Self {
        Self {
            workshop,
            limits,
            witness: Mutex::default(),
        }
    }

    fn rows_of(&self, page: Option<&Page>) -> NonZeroUsize {
        let asked = page.and_then(|page| NonZeroUsize::new(page.most as usize));
        asked.unwrap_or(self.limits.rows).min(self.limits.most_rows)
    }

    fn when(&self, seconds: Option<NonZeroU32>, incident: Option<u64>) -> Result<When, Refusal> {
        match (seconds, incident) {
            // Два времени сразу: которое из них имели в виду, гадать не станем.
            (Some(_), Some(_)) => Err(malformed("incident")),
            (_, Some(incident)) => Ok(When::Around(FragmentId(incident))),
            (seconds, None) => {
                let seconds = seconds.unwrap_or(self.limits.seconds).get();
                Ok(When::Last(Duration::from_secs(seconds.into())))
            }
        }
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
        let mut told = valued(&status)?;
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
        let start = match input::after(page)? {
            None => 0,
            Some(last) => {
                let place = incidents.iter().position(|own| own.id.0 == last);
                place.ok_or_else(|| told(NoAnswer::NoSuchIncident))? + 1
            }
        };
        let shown = &incidents[start..];
        let shown = &shown[..self.rows_of(page).get().min(shown.len())];
        let is_all = start + shown.len() == incidents.len();
        let last = shown.last().filter(|_| !is_all);
        Ok(Reading {
            items: valued(&shown)?,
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
            "incident": valued(&incidents.find(|own| own.id == id))?,
            "program": {
                "version": env!("CARGO_PKG_VERSION"),
                "os": std::env::consts::OS,
                "processor": std::env::consts::ARCH,
            },
            "period": valued(&story.period())?,
            "records": story.entries().len(),
            "losses": valued(&story.losses())?,
            "explanation": about.map(|about| valued(&story.explain(about))).transpose()?,
        }))
    }

    /// Путь от просьбы до показа.
    fn chain(&self, client: ClientId, input: &ChainInput) -> Result<Value, Refusal> {
        let about = asked_about(client, input.about.as_ref(), input.operation.as_ref())?;
        let about = about.ok_or_else(|| malformed("about"))?;
        let when = self.when(input.seconds, input.incident)?;
        let story = self.witness()?.story(when).map_err(told)?;
        chains::told(&story, about, self.limits.most_rows)
    }

    fn journal(
        &self,
        client: ClientId,
        input: &JournalInput,
        page: Option<&Page>,
    ) -> Result<Reading, Refusal> {
        let about = asked_about(client, input.about.as_ref(), input.operation.as_ref())?;
        let scope = match (about, input.relation) {
            (None, _) => Scope::Everything,
            (Some(about), Relation::Itself) => Scope::About(about),
            (Some(about), Relation::Origins) => Scope::OriginsOf(about),
            (Some(about), Relation::Consequences) => Scope::ConsequencesOf(about),
        };
        let edge = |own: Option<i64>, open| own.map_or(open, Moment::from_nanoseconds);
        let during = Period {
            from: edge(input.from_ns, Period::ALWAYS.from),
            to: edge(input.to_ns, Period::ALWAYS.to),
        };
        if during.from > during.to {
            return Err(malformed("to_ns"));
        }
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
            when: self.when(input.seconds, input.incident)?,
            scope,
            branch: input.branch,
            during,
            subsystems: subsystems.collect::<Result<_, _>>()?,
            names: input.names.clone(),
            depth,
            after: match page.and_then(|page| page.after.as_deref()) {
                None => None,
                Some(place) => Some(serde_json::from_str(place).map_err(|_| broken_page())?),
            },
            most: self.rows_of(page),
        };
        let story = self.witness()?.story(question.when).map_err(told)?;
        let answer = story.answer(&question.query());
        let next = answer.next.map(|place| valued(&place)).transpose()?;
        let next = next.map(|place| place.to_string());
        let mut items = valued(&answer)?;
        if let Some(items) = items.as_object_mut() {
            // Продолжение у всех страниц лежит на одном месте: рядом с ними.
            items.remove("next");
        }
        Ok(Reading { items, next })
    }

    fn explain(&self, input: &ExplainInput) -> Result<Value, Refusal> {
        let about = subject(&input.about)?;
        let when = self.when(input.seconds, input.incident)?;
        let story = self.witness()?.story(when).map_err(told)?;
        let explanation = story.explain(about);
        let is_certain = explanation.is_certain();
        let mut told = valued(&explanation)?;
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

    /// Докуда посчитана физика главного монтажа. Знает это программа, которая его показывает. `frozen` — тот же снимок, по
    /// которому ядро проверило права: версия в ответе одна.
    fn physics(frozen: &Frozen) -> Result<Value, Refusal> {
        let seen = frozen.document.seen_from(Place::MAIN, &frozen.knowledge);
        let seen = seen.map_err(|gone| Refusal::from(operations::fault_of_place(gone)))?;
        let bodies = frozen.knowledge.bodies_of(&seen);
        let readiness = bodies.and_then(|bodies| bodies.readiness());
        let basis = bodies.and_then(|bodies| bodies.basis());
        let broken = bodies.and_then(|bodies| bodies.broken());
        Ok(json!({
            "is_counted_here": bodies.is_some(),
            "readiness": readiness.map(|own| json!({
                "starts_s": own.start.as_secs_f64(),
                "ready_until_s": own.ready.as_secs_f64(),
                "ends_s": own.end.as_secs_f64(),
            })),
            "basis": basis.map(|own| json!({
                "because": recount_name(own.reason),
                "kept_until_s": own.kept_until.map(Time::as_secs_f64),
                "reshaped": names_of(&own.reshaped),
                "edited": names_of(&own.edited),
            })),
            // Дальше предметы стоят там, где их застал отказ. Почему, говорит запись physics.failed.
            "broken": broken.map(|lost| json!({
                "from_s": lost.over.start.as_secs_f64(),
                "to_s": lost.over.end.as_secs_f64(),
            })),
            "revision": frozen.revision,
        }))
    }
}

/// Почему физику посчитали заново или не стали: постоянные имена для клиента.
const fn recount_name(reason: Recount) -> &'static str {
    match reason {
        Recount::First => "first_time",
        Recount::Kept => "read_from_file",
        Recount::Nothing => "nothing_changed_for_physics",
        Recount::Steps => "motion_changed",
        Recount::Bodies => "bodies_changed",
        Recount::Unfinished => "earlier_was_unfinished",
    }
}

fn names_of(clips: &[ClipId]) -> Vec<String> {
    clips.iter().map(|clip| clip.name()).collect()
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
                "Докуда посчитана физика главного монтажа, что в ней взято готовым и почему остальное считали заново: `reshaped` — \
                 у кого изменился силуэт, `edited` — кого правили.",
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
            deep(
                CHAIN,
                "Путь от жеста или просьбы до показа: звенья по времени, связи между ними с разветвлениями, через сколько что \
                 дошло до конца и на сколько могут врать часы.",
                input::schema_of::<ChainInput>(),
            ),
            deep(
                CAPTURES,
                "Что снято ради происшествия: точка, клип, момент, размеры, вид чисел, цвет и что ужато. Байты — ресурс, \
                 названный у каждого снимка.",
                captures::list_input(),
            ),
            deep(
                CONTENTS,
                "Что вошло бы в отчёт о происшествии: куски с размерами и видом содержимого, чего нет и почему, чего по нему \
                 не сказать. Пишет его diagnostics.save_report.",
                reports::contents_input(),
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

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let ReadingAsked {
            query, input, page, ..
        } = *asked;
        let whole = |items: Value| Reading { items, next: None };
        let bare = || input::read::<Nothing>(input);
        match query {
            STATUS => bare().and_then(|_| self.status()).map(whole),
            INCIDENTS => bare().and_then(|_| self.incidents(page)),
            REPORT => self.report(&input::read(input)?).map(whole),
            JOURNAL => self.journal(asked.client, &input::read(input)?, page),
            CHAIN => self.chain(asked.client, &input::read(input)?).map(whole),
            EXPLAIN => self.explain(&input::read(input)?).map(whole),
            MEMORY => bare().and_then(|_| self.memory()).map(whole),
            CACHE => bare().map(|_| whole(cache())),
            PHYSICS => bare().and_then(|_| Self::physics(&asked.frozen)).map(whole),
            CAPTURES => captures::listed(&self.witness()?, input),
            CONTENTS => reports::contents(&self.witness()?, input),
            other => Err(Refusal::new(RefusalCode::UnknownOperation).with("got", other)),
        }
    }
}

/// Действий у этого порта два: снять кадры изнутри и записать отчёт.
impl Actions for Diagnostics {
    fn list(&self) -> Vec<Capability> {
        vec![captures::action(), reports::action()]
    }

    fn ready(&self, _: &str) -> Result<(), Refusal> {
        if self.witness()?.is_on() {
            return Ok(());
        }
        Err(told(NoAnswer::IsOff))
    }

    /// Снимают то, что показывают, а рассказывают о том, что было: какой проект открыт сейчас, не важно.
    fn is_about_project(&self, _: &str, _: &Value) -> bool {
        false
    }

    fn access(&self, action: &str, input: &Value) -> Result<Vec<Access>, Refusal> {
        match action {
            reports::SAVE => reports::access(input),
            _ => Ok(Vec::new()),
        }
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        let witness = self.witness()?;
        match action {
            reports::SAVE => reports::save(&witness, asked, input),
            _ => captures::perform(&witness, asked, input),
        }
    }
}

/// Какие поля отвечает каждое чтение этого порта.
fn answer_of(id: &str) -> Value {
    match id {
        STATUS => answers::status(),
        INCIDENTS => answers::incidents(),
        REPORT => answers::report(),
        JOURNAL => answers::journal(),
        CHAIN => answers::chain(),
        EXPLAIN => answers::explain(),
        CAPTURES => answers::captures(),
        CONTENTS => answers::contents(),
        MEMORY => answers::memory(),
        CACHE => answers::cache(),
        PHYSICS => answers::physics(),
        // Новое чтение без полей проверка описания программы не пропустит.
        _ => json!({ "type": "object" }),
    }
}

fn described(id: &str, summary: &str, input: Value, right: Right) -> Capability {
    let of_black_box = id.starts_with("diagnostics.");
    let refusals: &[&str] = match id {
        MEMORY => &[reasons::CARD_NOT_OPENED],
        REPORT | JOURNAL | EXPLAIN | CHAIN | CAPTURES | CONTENTS => &[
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
        output: answer_of(id),
        rights: vec![right],
        // Журнал, память и кеш у программы одни на все ветки. Про ветку спрашивает только физика.
        rights_by_input: Vec::new(),
        acts_on: if id == PHYSICS {
            ActsOn::OneVariant
        } else {
            ActsOn::Whole
        },
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: refusals.iter().map(|name| (*name).to_owned()).collect(),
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

pub(super) fn told(why: NoAnswer) -> Refusal {
    let (code, reason) = match why {
        NoAnswer::IsOff => (RefusalCode::Unavailable, reasons::RECORDING_OFF),
        NoAnswer::NoSuchIncident => (RefusalCode::NotFound, reasons::INCIDENT_GONE),
        NoAnswer::StillRecording => (RefusalCode::NotReady, reasons::INCIDENT_STILL_RECORDING),
        NoAnswer::OnDiskOnly => (RefusalCode::Unavailable, reasons::INCIDENT_ON_DISK),
    };
    Refusal::new(code).because(reason)
}

/// Ответ чёрного ящика значением. Не перевёлся — это сбой, а не пустой ответ.
pub(super) fn valued(answer: &impl Serialize) -> Result<Value, Refusal> {
    serde_json::to_value(answer).map_err(|error| {
        eprintln!("Ответ чёрного ящика не перевёлся: {error}");
        Refusal::new(RefusalCode::Failed)
            .because(reasons::ENGINE_FAILED)
            .with("why", "unreadable_answer")
    })
}
