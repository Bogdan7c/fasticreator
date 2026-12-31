//! `cache.prepare`: то, без чего монтаж играет с заминками, готовят заранее, и `cache.progress`: сколько уже готово.
//!
//! Служба одна на всех, кто пишет плёнки кеша впрок: помощник у видеокарты один, и порядок дел важнее их числа. Чего не хватает, решает память
//! ([`KnownProxies`](crate::engine::ahead::KnownProxies)), а здесь — за что взяться сейчас. Сама она берётся за дело, только когда монтаж показывает окно: без него копии не нужны
//! никому, пока о них не попросят.
use super::{
    helper::{self, Pace},
    measure::HAND,
    tries::not_written,
    turns::{Urgent, Waits},
};
use crate::{
    cache_making::CacheTask,
    engine::{
        ahead::proxies::{ProxyJob, ProxyPlan},
        helper_channel::HelperFailure,
        to_media_time,
    },
    model::{knowledge::Knowledge, project::Project},
    session::works::{
        craft::{
            About, Asking, Craft, Described, Inputs, Made, Ordered, SignsOfLife, Telling, Wanted,
        },
        standing::Situation,
        tools::Memory,
        underway::{Underway, left},
    },
};
use kernel::{Frozen, Reading, ReadingAsked, reasons};
use media_engine::films::{FilmCoder, FilmRecipe};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    collections::HashSet,
    sync::{Arc, mpsc::TryRecvError},
    time::Duration,
};

pub const PREPARE: &str = "cache.prepare";
pub const PROGRESS: &str = "cache.progress";

/// Как часто смотреть, составлен ли план: считает его соседний поток.
const LOOKS_EVERY: Duration = Duration::from_millis(5);

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrepareInput {
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

pub enum PrepareErrand {
    /// Одно дело, за которое взялись сами.
    Own(ProxyJob),
    /// Попросили приготовить всё, чего не хватает этому монтажу.
    Asked {
        frozen: Box<Frozen>,
        #[expect(dead_code, reason = "пока поручение живо, работа впрок ему уступает")]
        waits: Waits,
    },
}

pub(super) struct Prepare {
    pub urgent: Urgent,
}

impl Craft for Prepare {
    type Input = PrepareInput;
    type Errand = PrepareErrand;

    fn described(&self) -> Described {
        Described {
            id: PREPARE,
            summary: "Готовит заранее то, без чего монтаж играет с заминками: мерит, с каким трудом разбираются файлы, и пишет лёгкие копии тяжёлых. Открытое окно \
                      делает это само, когда рука спокойна; просят об этом, чтобы дождаться конца, и там, где окна нет. Кусок, который не вышел, работы не срывает: сколько осталось, \
                      говорит итог.",
            doing: "Preparing the montage",
            occupation: HAND,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::Engineering],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                reasons::PROXY_NOT_WRITTEN,
                reasons::CARD_NOT_OPENED,
                reasons::HELPER_NOT_STARTED,
            ],
        }
    }

    fn variant_of(&self, input: &PrepareInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        _: PrepareInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<PrepareErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let errand = PrepareErrand::Asked {
            frozen: Box::new(frozen.clone()),
            waits: self.urgent.waits(),
        };
        Ok(Ordered::about(frozen, errand))
    }

    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, PrepareErrand>> {
        let Memory {
            ahead: known,
            attention,
            ..
        } = now.memory;
        self.urgent.tells(attention);
        let mut documents = now.open.documents.iter();
        let shown = documents.find(|own| own.variant == now.open.shown);
        let (Some(plan), Some(shown)) = (known.proxies.of_shown(), shown) else {
            return Vec::new();
        };
        let obstacles = known.preparing.obstacles();
        if self.urgent.is_waited_for() || obstacles.window_cannot_wait {
            return Vec::new();
        }
        let begun = known.preparing.begun();
        let is_begun = |job: &ProxyJob| begun.as_ref() == Some(&key_of(job));
        // От проб форматов зависит, чем писать остальное. Начатое тем временем доделывают.
        let stop_new = obstacles.stop_new() || known.films.is_in_doubt();
        let mut jobs = plan.in_order(to_media_time(attention.looked_at().moment));
        jobs.retain(|job| {
            let has_to_wait = stop_new || obstacles.reads_files && job.is_measuring();
            !has_to_wait || is_begun(job)
        });
        let wanted = jobs.into_iter().enumerate().map(|(place, job)| {
            let key = key_of(&job);
            let order = move || Ordered::ahead(shown.clone(), PrepareErrand::Own(job));
            let wanted = Wanted::new(key, order);
            // Помощник за прежнее ещё не взялся, а человек уже смотрит на другое место: начинают оттуда.
            if place == 0 && begun.is_none() {
                wanted.overtaking()
            } else {
                wanted
            }
        });
        wanted.collect()
    }

    fn inputs(&self, _: &PrepareErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none(
            "копия зависит от файла и рецепта, и нужна она любому монтажу, где этот файл виден",
        )
    }

    fn make(&self, errand: &PrepareErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        match errand {
            PrepareErrand::Own(job) => {
                let pace = Pace::Ahead {
                    calm: underway.settings().calm,
                };
                do_one(job, pace, underway, &mut |done| underway.report(done))??;
                Ok(Made::told(Map::new()))
            }
            PrepareErrand::Asked { frozen, .. } => do_everything(&frozen.document, underway),
        }
    }

    fn readings(&self) -> Vec<Telling> {
        vec![progress()]
    }

    fn read(&self, _: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        Ok(Reading {
            items: json!([told_of(&memory.ahead.proxies.plan())]),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        use crate::session::works::{proof, proof_kinds as kinds};
        let film = crate::session::works::fake::spoken_film_with_music();
        let lacks = [
            kinds::PICTURE,
            kinds::NOTES,
            kinds::BESIDE_THE_FILM,
            kinds::DRESSED_CLIPS,
            kinds::SPEECH,
            &[kinds::ANSWERS],
        ];
        proof::Stage::of(film, json!({}), lacks)
    }
}

/// Одно и то же дело узнают по этому имени: что, из чего и как. Место файла в монтаже в него не входит — правка дела не меняет.
fn key_of(job: &ProxyJob) -> String {
    match job {
        ProxyJob::Weigh { source, .. } => format!("weigh:{}", source.display()),
        ProxyJob::Make { part, recipe } => format!("proxy:{part:?}:{recipe:?}"),
    }
}

/// Делает одно дело и рассказывает памяти, что вышло. Внутренний отказ — о самом деле: повторять его тем же способом незачем.
fn do_one(
    job: &ProxyJob,
    pace: Pace,
    underway: &Underway<'_>,
    say: &mut dyn FnMut(f32),
) -> Result<Result<(), Refusal>, Refusal> {
    let known = &underway.tools().ahead.known;
    let task = match job {
        ProxyJob::Weigh { source, from } => CacheTask::WeighFile {
            source: source.clone(),
            from: from.ticks(),
        },
        ProxyJob::Make { part, recipe } => CacheTask::Proxy {
            part: part.clone(),
            recipe: recipe.clone(),
        },
    };
    let begin = || known.preparing.begins(key_of(job));
    let made = match helper::make(underway, &task, pace, begin, say) {
        // Помощник не завёлся. Больше этого дела не просят, иначе за ним стояло бы всё остальное.
        Err(refusal) if refusal.reason.as_deref() == Some(reasons::HELPER_NOT_STARTED) => {
            let failure = HelperFailure::from("The helper did not start".to_owned());
            note(job, Err(&failure), underway);
            return Ok(Err(refusal));
        }
        made => made?,
    };
    note(job, made.as_ref().copied(), underway);
    Ok(made.map_err(|failure| not_written(&failure)))
}

/// Запоминает, чем кончилось дело: от этого зависит, чего ещё не хватает.
fn note(job: &ProxyJob, made: Result<(), &HelperFailure>, underway: &Underway<'_>) {
    let known = &underway.tools().ahead.known;
    match (job, made) {
        (ProxyJob::Weigh { source, .. }, made) => {
            if let Err(failure) = made {
                eprintln!("Файл {} не измерен: {failure:?}", source.display());
            }
            known.proxies.weighed(source);
        }
        (ProxyJob::Make { part, .. }, Ok(())) => known.proxies.arrived(part),
        (ProxyJob::Make { part, recipe }, Err(failure)) => {
            eprintln!("Копия {} не готова: {failure:?}", part.source.display());
            suspect(recipe, underway);
            let (part, recipe) = (part.clone(), recipe.clone());
            known.proxies.lost(part, recipe, failure.clone());
        }
    }
}

/// Виноват может быть и сам формат видеокарты: проба это покажет, и автоматика возьмёт другой.
fn suspect(recipe: &FilmRecipe, underway: &Underway<'_>) {
    if let FilmCoder::Card(format) = recipe.coder {
        underway.tools().ahead.known.films.suspect(format);
    }
}

/// Готовит всё, чего не хватает этому монтажу, одно за другим.
fn do_everything(document: &Project, underway: &Underway<'_>) -> Result<Made, Refusal> {
    let known = &underway.tools().ahead.known;
    let mut tried = HashSet::new();
    loop {
        let plan = plan_for(document, underway)?;
        let moment = underway.tools().attention.looked_at().moment;
        let mut jobs = plan.in_order(to_media_time(moment)).into_iter();
        let job = jobs.find(|job| !tried.contains(job));
        let job = job.filter(|_| !known.preparing.obstacles().is_cache_full);
        let Some(job) = job else {
            return Ok(Made::told(Map::from_iter([(
                "proxies".to_owned(),
                told_of(&plan),
            )])));
        };
        let (ready, whole) = plan.progress().unwrap_or((0, 1));
        let mut say = |done: f32| underway.report((ready as f32 + done) / whole as f32);
        // О неудаче помнит план, а остальным кускам она не мешает.
        let _ = do_one(&job, Pace::Asked, underway, &mut say)?;
        tried.insert(job);
    }
}

/// Чего не хватает монтажу из просьбы. Пока план считают, работа ждёт: он ходит на диск, и молчит он — молчит и она.
fn plan_for(document: &Project, underway: &Underway<'_>) -> Result<Arc<ProxyPlan>, Refusal> {
    let known = &underway.tools().ahead.known.proxies;
    let answer = known.plan_of(Box::new(document.clone()), &underway.settings().proxies);
    loop {
        match answer.try_recv() {
            Ok(plan) => return Ok(plan),
            Err(TryRecvError::Disconnected) => {
                // Записей о видеокарте не нашлось. Почему, знает мастерская.
                let why = underway.tools().workshop.for_file().err();
                let unknown =
                    || Refusal::new(RefusalCode::Failed).because(reasons::CARD_NOT_OPENED);
                return Err(why.unwrap_or_else(unknown));
            }
            Err(TryRecvError::Empty) if underway.should_stop() => return Err(left()),
            Err(TryRecvError::Empty) => {
                underway.wait_for_news_within(LOOKS_EVERY);
            }
        }
    }
}

fn told_of(plan: &ProxyPlan) -> Value {
    json!({
        "what": "proxies",
        "ready": plan.ready(),
        "missing": plan.missing(),
        "unmeasured": plan.unmeasured(),
    })
}

/// Описание чтения `cache.progress`.
fn progress() -> Telling {
    let kind = json!({
        "type": "object",
        "properties": {
            "what": { "enum": ["proxies"], "description": "Что готовят: proxies — лёгкие копии файлов, кусками." },
            "ready": { "type": "integer", "description": "Сколько кусков нужно монтажу и уже лежит в кеше." },
            "missing": { "type": "integer", "description": "Сколько ещё не написано. Кусок, который не вышел, сюда не входит." },
            "unmeasured": {
                "type": "integer",
                "description": "О скольких файлах ещё не решили, нужна ли им копия: их не мерили.",
            },
        },
        "required": ["what", "ready", "missing", "unmeasured"],
    });
    Telling {
        id: PROGRESS,
        summary: "Что готово впрок для монтажа, который показывает окно, а без окна — для того, о котором просили последним. Копии выключены в настройках, или они не нужны, — все числа нули.",
        input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        output: json!({ "type": "array", "items": kind }),
        rights: &[Right::ReadTelemetry],
        acts_on: ActsOn::Whole,
        refusals: &[],
    }
}
