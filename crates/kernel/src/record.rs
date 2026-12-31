//! Что ядро пишет в общий журнал. Номер операции в журнале считается из клиента и ключа, поэтому любой слой
//! получит тот же номер сам.
use crate::{events::Cause, leases::LeaseEnd, reasons};
use protocol::{
    ClientId, EventNumber, Gap, Job, JobState, OperationId, QuestionId, Refusal, ResourceId,
    Revision, VariantId,
};
use std::hash::{DefaultHasher, Hash, Hasher};
use trace::{Label, Level, Subsystem, Value};

static JOINED: Label = Label::new(Subsystem::Clients, Level::Events, "clients.joined")
    .with_values(&["client", "connection"]);
static LEFT: Label =
    Label::new(Subsystem::Clients, Level::Events, "clients.left").with_values(&["client"]);
static FORGOTTEN: Label =
    Label::new(Subsystem::Clients, Level::Events, "clients.forgotten").with_values(&["client"]);
static RIGHTS: Label = Label::new(Subsystem::Clients, Level::Events, "clients.rights_changed")
    .with_values(&["client"]);
static ASKED: Label = Label::new(Subsystem::Clients, Level::Events, "clients.asked")
    .with_values(&["client", "question"]);
static ANSWERED: Label = Label::new(Subsystem::Clients, Level::Events, "clients.answered")
    .with_values(&["client", "question", "allowed"]);
static ANSWER_ENDED: Label = Label::new(Subsystem::Clients, Level::Events, "clients.answer_ended")
    .with_values(&["client", "question"]);
static REFUSED: Label = Label::new(Subsystem::Clients, Level::Events, "clients.refused")
    .with_values(&["client", "code"]);
static GAP: Label = Label::new(Subsystem::Clients, Level::Events, "clients.events_lost")
    .with_values(&["client", "lost", "resume_after"]);
static LEASED: Label = Label::new(Subsystem::Clients, Level::Telemetry, "clients.leased")
    .with_values(&["client", "resource", "bytes"]);
static RETURNED: Label = Label::new(Subsystem::Clients, Level::Telemetry, "clients.lease_ended")
    .with_values(&["resource", "why"]);
static REPEATED: Label =
    Label::new(Subsystem::Commands, Level::Events, "commands.repeated").with_values(&["client"]);
static RECEIVED: Label =
    Label::new(Subsystem::Commands, Level::Telemetry, "commands.received").with_values(&["client"]);
static APPLIED: Label =
    Label::new(Subsystem::Commands, Level::Events, "commands.applied").with_values(&["client"]);
static UNDONE: Label =
    Label::new(Subsystem::Commands, Level::Events, "commands.undone").with_values(&["client"]);
static ACTED: Label =
    Label::new(Subsystem::Commands, Level::Events, "commands.acted").with_values(&["client"]);
static CRASHED: Label = Label::new(Subsystem::Commands, Level::Events, "commands.crashed");
static DAMAGED: Label = Label::new(Subsystem::Commands, Level::Events, "session.damaged");
static OPENED: Label = Label::new(Subsystem::Files, Level::Events, "project.opened");
static SAVED: Label = Label::new(Subsystem::Files, Level::Events, "project.saved");
static FILE_TROUBLE: Label =
    Label::new(Subsystem::Files, Level::Events, "project.file_trouble").with_values(&["why"]);
static JOB: Label =
    Label::new(Subsystem::Jobs, Level::Telemetry, "jobs.changed").with_values(&["state", "event"]);
static JOB_OVER: Label = Label::new(Subsystem::Jobs, Level::Events, "jobs.over")
    .with_values(&["state", "event", "ran_ms", "memory"]);
static RESULT_DROPPED: Label =
    Label::new(Subsystem::Jobs, Level::Events, "jobs.result_dropped").with_values(&["settled"]);

/// Номер операции в журнале. Одинаковые ключи разных клиентов дают разные номера.
pub fn operation_number(client: ClientId, operation: &OperationId) -> trace::OperationId {
    let mut hasher = DefaultHasher::new();
    (client, operation).hash(&mut hasher);
    trace::OperationId::new(hasher.finish())
}

fn origin(client: Option<ClientId>, operation: Option<&OperationId>) -> Option<trace::OperationId> {
    Some(operation_number(client?, operation?))
}

fn number(client: ClientId) -> Value {
    Value::count(client.0)
}

/// Заказчика может и не быть: тогда ноль, у клиентов такого номера нет.
fn of_client(client: Option<ClientId>) -> Value {
    Value::count(client.map_or(0, |client| client.0))
}

pub(crate) fn joined(client: ClientId, connection: u64) {
    trace::event(&JOINED)
        .value(number(client))
        .value(Value::count(connection))
        .send();
}

pub(crate) fn left(client: ClientId) {
    trace::event(&LEFT).value(number(client)).send();
}

pub(crate) fn forgotten(client: ClientId) {
    trace::event(&FORGOTTEN).value(number(client)).send();
}

pub(crate) fn rights_changed(client: ClientId) {
    trace::event(&RIGHTS).value(number(client)).send();
}

pub(crate) fn asked(client: ClientId, question: QuestionId) {
    trace::event(&ASKED)
        .value(number(client))
        .value(Value::count(question.0))
        .send();
}

pub(crate) fn answered(client: ClientId, question: QuestionId, is_allowed: bool) {
    trace::event(&ANSWERED)
        .value(number(client))
        .value(Value::count(question.0))
        .value(Value::code(i64::from(is_allowed)))
        .send();
}

pub(crate) fn answer_ended(client: ClientId, question: QuestionId) {
    trace::event(&ANSWER_ENDED)
        .value(number(client))
        .value(Value::count(question.0))
        .send();
}

pub(crate) fn refused(cause: &Cause, refusal: &Refusal) {
    trace::event(&REFUSED)
        .caused_by(origin(cause.client, cause.operation.as_ref()))
        .value(of_client(cause.client))
        .value(Value::code(refusal.code as i64))
        .send();
}

pub(crate) fn events_lost(client: ClientId, gap: &Gap) {
    trace::event(&GAP)
        .value(number(client))
        .value(Value::count(gap.lost.unwrap_or(0)))
        .value(Value::count(gap.resume_after.0))
        .send();
}

pub(crate) fn leased(client: ClientId, resource: ResourceId, bytes: u64) {
    trace::event(&LEASED)
        .value(number(client))
        .value(Value::count(resource.0))
        .value(Value::bytes(bytes))
        .send();
}

pub(crate) fn lease_ended(resource: ResourceId, why: LeaseEnd) {
    trace::event(&RETURNED)
        .value(Value::count(resource.0))
        .value(Value::code(why as i64))
        .send();
}

pub(crate) fn repeated(client: ClientId, operation: &OperationId) {
    trace::event(&REPEATED)
        .about(operation_number(client, operation))
        .value(number(client))
        .send();
}

/// Просьба пришла: отсюда считают, сколько ждали ответа и картинки.
pub(crate) fn received(client: ClientId, operation: &OperationId) {
    trace::event(&RECEIVED)
        .about(operation_number(client, operation))
        .value(number(client))
        .send();
}

/// Вышла версия документа в этой ветке.
pub(crate) fn applied(client: ClientId, operation: &OperationId, at: (VariantId, Revision)) {
    released(&APPLIED, (Some(client), Some(operation)), None, at);
}

/// Версию принесла готовая работа. Просьба за ней та же, что и за самой работой, но между собой их связывает только этот номер. Работу могла
/// завести и сама программа: тогда ни заказчика, ни просьбы у версии нет.
pub(crate) fn applied_by_job(job: protocol::JobId, cause: &Cause, at: (VariantId, Revision)) {
    let customer = (cause.client, cause.operation.as_ref());
    released(&APPLIED, customer, Some(trace::JobId::new(job.0)), at);
}

pub(crate) fn undone(client: ClientId, operation: &OperationId, at: (VariantId, Revision)) {
    released(&UNDONE, (Some(client), Some(operation)), None, at);
}

fn released(
    label: &'static Label,
    (client, operation): (Option<ClientId>, Option<&OperationId>),
    job: Option<trace::JobId>,
    (variant, revision): (VariantId, Revision),
) {
    trace::event(label)
        .about(trace::RevisionId::new(revision.0))
        .about(trace::VariantId::new(variant.0))
        .caused_by(origin(client, operation))
        .caused_by(job)
        .value(of_client(client))
        .send();
}

/// Клиент сделал что-то вне документа.
pub(crate) fn acted(client: ClientId, operation: &OperationId) {
    trace::event(&ACTED)
        .about(operation_number(client, operation))
        .value(number(client))
        .send();
}

/// Чужой код упал. Что именно, скажет обычный вывод программы: здесь только место в общем порядке.
pub(crate) fn crashed() {
    trace::event(&CRASHED).send();
}

pub(crate) fn session_damaged() {
    trace::event(&DAMAGED).send();
}

pub(crate) fn opened(revision: Revision) {
    trace::event(&OPENED)
        .about(trace::RevisionId::new(revision.0))
        .about(trace::VariantId::new(VariantId::MAIN.0))
        .send();
}

pub(crate) fn saved(revision: Revision, cause: &Cause) {
    trace::event(&SAVED)
        .about(trace::RevisionId::new(revision.0))
        .caused_by(origin(cause.client, cause.operation.as_ref()))
        .send();
}

pub(crate) fn file_trouble(reason: Option<&str>) {
    // Старые номера не переставляют: по ним читают прежние записи.
    let why = match reason {
        None => 0,
        Some(reasons::FILE_CHANGED_OUTSIDE) => 1,
        Some(reasons::FILE_OPEN_ELSEWHERE) => 2,
        Some(reasons::FILE_LOCK_UNREADABLE) => 4,
        Some(_) => 3,
    };
    trace::event(&FILE_TROUBLE).value(Value::code(why)).send();
}

pub(crate) fn job_changed(job: &Job, event: EventNumber) {
    let label = if job.state.is_over() { &JOB_OVER } else { &JOB };
    let mut record = trace::event(label);
    let _ = record
        .about(trace::JobId::new(job.id.0))
        .caused_by(origin(job.owner, job.operation.as_ref()))
        .caused_by_each(job.after.iter().map(|id| trace::JobId::new(id.0)))
        .value(Value::code(state_code(&job.state)))
        .value(Value::count(event.0));
    if job.state.is_over() {
        let _ = record
            .value(Value::count(job.cost.run_ms))
            .value(Value::bytes(job.cost.memory_bytes));
    }
    record.send();
}

pub(crate) fn result_dropped(job: protocol::JobId, settled: crate::Settled) {
    trace::event(&RESULT_DROPPED)
        .about(trace::JobId::new(job.0))
        .value(Value::code(settled as i64))
        .send();
}

/// Номера состояний в журнале. Старые номера не переставляют: по ним читают прежние записи.
const fn state_code(state: &JobState) -> i64 {
    match state {
        JobState::Queued { .. } => 1,
        JobState::Running { .. } => 2,
        JobState::Paused => 3,
        JobState::Stopping => 4,
        JobState::Done { .. } => 5,
        JobState::Outdated => 6,
        JobState::Failed { .. } => 7,
        JobState::Cancelled => 8,
        JobState::Publishing { .. } => 9,
    }
}
