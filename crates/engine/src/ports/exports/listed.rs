//! Чтение `export.list`: видео, которые заказали человек и программы, пока их помнят.
//!
//! Чужого о видео рассказывают ровно столько, сколько видно в самом списке работ: номер, ход и версию. Куда человек кладёт файл, узнаёт только тот,
//! кто его туда и положил.
use super::{
    super::input,
    EXPORT,
    refusals::{failed, not_written},
};
use crate::export::{ExportDesk, ExportJobId, ExportPhase};
use kernel::{Host, Reading, ReadingAsked};
use operations::Content;
use protocol::{
    ActsOn, Capability, CapabilityKind, ClientId, HistoryEffect, JobId, JobInput, JobState,
    Refusal, RefusalCode, Right,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

pub const LIST: &str = "export.list";

/// Имя, под которым среди входов работы лежит номер строки: снимок монтажа ждёт в ней, и по нему же работу находят раньше, чем до неё дошла очередь.
pub(super) const LINE: &str = "export";

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Nothing {}

/// Одно видео глазами того, кто спросил.
#[derive(Serialize, JsonSchema)]
struct Told {
    export: u64,
    /// Работа последней попытки. Нет её — заказ ещё не дошёл до ядра.
    #[serde(skip_serializing_if = "Option::is_none")]
    job: Option<JobId>,
    revision: protocol::Revision,
    is_own: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(flatten)]
    state: JobState,
}

/// Чей это заказ и для какой версии. Живёт рядом с очередью, а не в ней: о ядре та не знает. Чужой повтор заказчика строки не меняет.
#[derive(Clone, Copy)]
pub(super) struct Origin {
    pub client: ClientId,
    pub input: JobInput,
    /// Работа ядра, когда её номер уже известен.
    pub job: Option<JobId>,
}

/// Откуда взялись строки общего списка.
#[derive(Clone, Default)]
pub(super) struct Origins(Arc<Mutex<BTreeMap<ExportJobId, Origin>>>);

impl Origins {
    fn all(&self) -> MutexGuard<'_, BTreeMap<ExportJobId, Origin>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn of(&self, export: ExportJobId) -> Option<Origin> {
        self.all().get(&export).copied()
    }

    /// Записывает новые и забывает те, чьих строк уже нет.
    pub fn add(&self, desk: &ExportDesk, new: impl IntoIterator<Item = (ExportJobId, Origin)>) {
        let listed: Vec<ExportJobId> = desk.queue().jobs().iter().map(|job| job.id()).collect();
        let mut all = self.all();
        all.extend(new);
        all.retain(|export, _| listed.contains(export));
    }

    /// Работа взялась за эту строку.
    pub fn is_begun(&self, export: ExportJobId, job: JobId) {
        if let Some(origin) = self.all().get_mut(&export) {
            origin.job = Some(job);
        }
    }
}

/// Работы ядра, которые ждут или идут, по строкам списка.
fn working(host: &Host) -> BTreeMap<ExportJobId, JobId> {
    let unfinished = host.unfinished_jobs(&[EXPORT]).into_iter();
    let line = |job: protocol::Job| {
        let export = job.versions.get(LINE).copied()?;
        Some((ExportJobId::numbered(export), job.id))
    };
    unfinished.filter_map(line).collect()
}

/// Работа этой строки, пока та не кончилась.
pub(super) fn job_of(host: &Host, export: ExportJobId) -> Option<JobId> {
    working(host).get(&export).copied()
}

pub(super) fn listed() -> Capability {
    Capability {
        id: LIST.to_owned(),
        kind: CapabilityKind::Query,
        summary: "Видео этой ветки, которые ждут, пишутся и уже кончились: новые сверху. Заказывал их человек или программа. Своё можно \
                  повторить действием export.retry, а куда кладут чужое, здесь не сказано."
            .to_owned(),
        input: input::schema_of::<Nothing>(),
        output: input::answer_schema_of::<Vec<Told>>(),
        rights: vec![Right::ReadProject],
        rights_by_input: Vec::new(),
        acts_on: ActsOn::OneVariant,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: Vec::new(),
    }
}

pub(super) fn read(
    asked: &ReadingAsked<'_>,
    host: &Host,
    desk: &ExportDesk,
    origins: &Origins,
) -> Result<Reading, Refusal> {
    let _: Nothing = input::read(asked.input)?;
    // Работы раньше строк: начатая между двумя взглядами иначе осталась бы без номера.
    let working = working(host);
    let mut told: Vec<Told> = Vec::new();
    {
        let queue = desk.queue();
        for job in queue.jobs().iter().rev() {
            let Some(origin) = origins.of(job.id()) else {
                continue;
            };
            if origin.input.variant != asked.frozen.variant {
                continue;
            }
            let is_own = origin.client == asked.client;
            let output = &job.snapshot().request().output;
            told.push(Told {
                export: job.id().number(),
                job: working.get(&job.id()).copied().or(origin.job),
                revision: origin.input.revision,
                is_own,
                path: is_own.then(|| shown(output)),
                state: state_of(job.phase(), is_own || asked.content == Content::Shown),
            });
        }
    }
    let after = input::after(asked.page)?;
    let start = match after {
        None => 0,
        // Кончившееся могли и забыть: продолжают с того, что старше.
        Some(last) => told
            .iter()
            .position(|own| own.export < last)
            .unwrap_or(told.len()),
    };
    let most = asked.page.map_or(usize::MAX, |page| page.most as usize);
    let left = told.split_off(start);
    let is_all = left.len() <= most;
    let shown: Vec<Told> = left.into_iter().take(most).collect();
    let last = shown.last().filter(|_| !is_all);
    Ok(Reading {
        next: last.map(|own| own.export.to_string()),
        items: serde_json::to_value(&shown).map_err(|error| {
            eprintln!("Список видео не перевёлся: {error}");
            Refusal::new(RefusalCode::Failed)
        })?,
    })
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Состояние строки словами работ. Подробности чужой неудачи открывает право на содержимое, как и у самой работы.
fn state_of(phase: &ExportPhase, is_open: bool) -> JobState {
    match phase {
        ExportPhase::Queued => JobState::Queued { ahead: None },
        ExportPhase::Running { progress } => JobState::Running {
            progress: Some(*progress),
        },
        ExportPhase::Cancelling => JobState::Stopping,
        ExportPhase::Succeeded => JobState::Done { result: None },
        ExportPhase::Cancelled => JobState::Cancelled,
        ExportPhase::Failed(reason) => JobState::Failed {
            refusal: if is_open {
                not_written(reason)
            } else {
                failed()
            },
        },
    }
}
