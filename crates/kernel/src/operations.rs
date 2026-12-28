//! Память об ответах: повтор после обрыва получает прежний ответ, а не вторую правку.
use crate::{
    detail::{Detail, ToldRefusal, weight_of_value},
    limits::OperationLimits,
    reasons,
    rights::Need,
};
use protocol::{
    EventNumber, OperationId, ProjectId, Receipt, Refusal, RefusalCode, Request, Revision, Value,
    VariantId,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    time::Duration,
};

/// Отпечаток просьбы: по нему повтор отличают от другого содержимого под тем же ключом. Живёт только в
/// памяти, поэтому рецепт можно менять.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fingerprint(u64, u64);

impl Fingerprint {
    /// Просьба из канала. Порядок полей в тексте на отпечаток не влияет.
    pub fn of(request: &Request) -> Result<Self, Refusal> {
        serde_json::to_value(request)
            .map(|parsed| Self::of_typed(&parsed))
            .map_err(|_| Refusal::new(RefusalCode::Malformed))
    }

    /// Просьба, которую не переводили в текст: её шлёт код внутри программы.
    pub fn of_typed(request: &impl Hash) -> Self {
        // Два независимых прохода: 128 бит случайно не совпадут.
        let pass = |salt: u8| {
            let mut hasher = DefaultHasher::new();
            hasher.write_u8(salt);
            request.hash(&mut hasher);
            hasher.finish()
        };
        Self(pass(0), pass(1))
    }
}

/// По чему поздний повтор отличают от новой просьбы, когда не помнят уже ни ответа, ни ключа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BasedOn {
    /// Версия этой ветки, которую клиент видел. Номера версий у веток общие, а идёт каждая сама: по чужой давность не судят.
    Revision(VariantId, Revision),
    /// Последнее событие, которое клиент видел. У действий вне документа версии нет, зато каждое оставляет событие.
    Event(EventNumber),
    /// Что дело ещё не сделано, видно по нему самому: жест, который просят подтвердить, открыт.
    StillOpen,
    /// Отличить нечем.
    Nothing,
}

/// Операция, как её узнают при повторе.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub project: ProjectId,
    pub id: OperationId,
    pub fingerprint: Fingerprint,
    pub based_on: BasedOn,
}

/// Чем закончилась операция. Копия стоит указателя: ответ о правке тысяч клипов отдают под замком.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Receipt(Arc<Receipt>),
    /// Действие вне документа.
    Done(Arc<Value>),
    Refused(Arc<Refusal>),
}

impl Reply {
    /// Запоминают не всякий ответ. «Сейчас не время» и «тебе нельзя» — не о самой просьбе: время придёт, право и связь
    /// вернут, и та же просьба обязана пройти.
    fn is_final(&self) -> bool {
        let Self::Refused(refusal) = self else {
            return true;
        };
        !refusal.may_retry() && refusal.code != RefusalCode::Forbidden
    }

    /// С какого события видно, что операция что-то сделала вне документа. `event` — последнее к тому времени, когда ответ
    /// запомнили. `None` — вне документа она не сделала ничего.
    fn acted_by(&self, event: EventNumber) -> Option<EventNumber> {
        match self {
            // О сделанном рассказало оно само.
            Self::Done(_) => Some(event),
            // Дело упало на полпути, и своего события у него могло не быть: разглядит его только тот, кто видел следующее.
            Self::Refused(refusal) => (refusal.code == RefusalCode::OutcomeUnknown)
                .then_some(EventNumber(event.0.saturating_add(1))),
            Self::Receipt(_) => None,
        }
    }
}

/// Ответ, который запоминают, и права, без которых его не отдают и повтору. Составляют его до замка: большой ответ, чтобы
/// взвесить, приходится обходить.
#[derive(Clone, Debug)]
pub struct Kept {
    reply: Reply,
    detail: Detail,
    needs: Vec<Need>,
    weight: usize,
}

/// Где в ответе действия, которое правит документ, лежит версия: сама квитанция у него — поле `receipt`.
const RELEASED_IN_OUTPUT: &str = "/receipt/revision";
const REPEATED_IN_OUTPUT: &str = "/receipt/repeated";

impl Kept {
    /// Правка вышла этой версией. Ответ составляли раньше, чем её узнали; место под неё в нём уже есть.
    #[must_use]
    pub(crate) fn released_as(mut self, revision: Revision) -> Self {
        match &mut self.reply {
            Reply::Receipt(receipt) => Arc::make_mut(receipt).revision = revision,
            Reply::Done(output) => {
                if let Some(place) = Arc::make_mut(output).pointer_mut(RELEASED_IN_OUTPUT) {
                    *place = revision.0.into();
                }
            }
            Reply::Refused(_) => {}
        }
        self
    }

    /// Просят ли повторить ту же просьбу: значит, она ничего не сделала.
    pub(crate) fn asks_to_retry(&self) -> bool {
        matches!(&self.reply, Reply::Refused(refusal) if refusal.may_retry())
    }
}

impl From<Receipt> for Kept {
    fn from(receipt: Receipt) -> Self {
        let named = receipt.touched.len() + receipt.created.len() + receipt.consequences.len();
        Self::weighing(1 + named, Reply::Receipt(Arc::new(receipt)))
    }
}

impl From<ToldRefusal> for Kept {
    fn from(told: ToldRefusal) -> Self {
        Self {
            detail: told.detail,
            ..Self::weighing(told.weight, Reply::Refused(told.refusal))
        }
    }
}

impl From<Refusal> for Kept {
    fn from(refusal: Refusal) -> Self {
        ToldRefusal::from(refusal).into()
    }
}

impl Kept {
    const fn weighing(weight: usize, reply: Reply) -> Self {
        Self {
            reply,
            detail: Detail::Nothing,
            needs: Vec::new(),
            weight,
        }
    }

    /// Действие вне документа выполнено, и вот что оно ответило.
    pub fn done(output: Arc<Value>) -> Self {
        Self::weighing(1 + weight_of_value(&output), Reply::Done(output))
    }

    /// Прежний ответ — тоже выдача: забрали хоть одно из этих прав, и повтор его уже не получит.
    #[must_use]
    pub fn on(self, needs: Vec<Need>) -> Self {
        Self { needs, ..self }
    }
}

/// Что ядро знает об операции.
#[derive(Clone, Debug, PartialEq)]
pub enum Recall {
    /// Её ещё не было: можно выполнять.
    New,
    /// Уже выполнена. Клиенту уходит прежний ответ.
    Repeated(Reply),
}

/// Прежний ответ и то, что надо сверить, прежде чем его отдать.
pub(crate) struct Former<'a> {
    pub reply: &'a Reply,
    pub needs: &'a [Need],
    pub detail: Detail,
}

/// Ключ принадлежит клиенту и проекту: у разных клиентов одинаковые ключи не встречаются.
type Key = (OperationId, ProjectId);

#[derive(Default)]
pub(crate) struct Operations {
    /// Под одним ключом бывает по ответу на проект: чаще всего он один.
    answers: HashMap<OperationId, Vec<Stored>>,
    /// Те же ключи от старых к новым.
    order: VecDeque<Key>,
    weight: usize,
    forgotten: HashSet<u64>,
    forgotten_order: VecDeque<Forgotten>,
    lost: Lost,
}

struct Stored {
    project: ProjectId,
    fingerprint: Fingerprint,
    kept: Kept,
    until: Duration,
    /// Последнее событие к этому времени.
    event: EventNumber,
    /// Ветка, которую правили. `None` — операцию узнают не по версии.
    variant: Option<VariantId>,
}

/// Операция, от которой осталась одна отметка.
#[derive(Clone, Copy)]
struct Forgotten {
    key: u64,
    released: Option<(VariantId, Revision)>,
    acted: Option<EventNumber>,
    /// Она что-то сделала, а не была отказом.
    has_done: bool,
}

/// Докуда не помнят уже ничего. Просьба, которая смотрела на время раньше этого, могла быть уже выполнена.
#[derive(Default)]
struct Lost {
    /// Последняя забытая версия каждой ветки.
    released: BTreeMap<VariantId, Revision>,
    acted: Option<EventNumber>,
    /// Забыто хоть что-то сделанное.
    has_any: bool,
}

impl Lost {
    fn could_be_done(&self, based_on: BasedOn) -> bool {
        match based_on {
            BasedOn::Revision(variant, seen) => {
                let edge = self.released.get(&variant);
                edge.is_some_and(|edge| seen < *edge)
            }
            BasedOn::Event(seen) => self.acted.is_some_and(|edge| seen < edge),
            BasedOn::StillOpen => false,
            BasedOn::Nothing => self.has_any,
        }
    }
}

/// Когда что-то запомнили.
#[derive(Clone, Copy)]
pub(crate) struct Moment {
    pub now: Duration,
    pub event: EventNumber,
}

impl Operations {
    /// `None` — операция новая.
    pub fn recall(&self, operation: &Operation) -> Result<Option<Former<'_>>, Refusal> {
        let same = self
            .answers
            .get(&operation.id)
            .map_or(&[][..], Vec::as_slice);
        let own = same.iter().find(|one| one.project == operation.project);
        if let Some(stored) = own {
            if stored.fingerprint == operation.fingerprint {
                return Ok(Some(Former {
                    reply: &stored.kept.reply,
                    needs: &stored.kept.needs,
                    detail: stored.kept.detail,
                }));
            }
            return Err(Refusal::new(RefusalCode::OperationMismatch)
                .because(reasons::OPERATION_CHANGED)
                .in_field("operation"));
        }
        // Та же просьба под тем же ключом уже выполнена, но в проекте, который с тех пор закрыли. Выполнить её здесь значило бы
        // сделать дело дважды, а промолчать — выдать старое за новое.
        if same
            .iter()
            .any(|one| one.fingerprint == operation.fingerprint)
        {
            return Err(unknown_outcome(reasons::OPERATION_OF_FORMER_PROJECT));
        }
        let is_forgotten = self.forgotten.contains(&short(&operation.id));
        if is_forgotten || self.lost.could_be_done(operation.based_on) {
            return Err(unknown_outcome(reasons::OPERATION_FORGOTTEN));
        }
        Ok(None)
    }

    /// Запоминает ответ и отдаёт то, что стало лишним. Первый ответ под ключом остаётся навсегда: чем бы ни кончилась другая
    /// просьба под тем же ключом, квитанцию выполненной правки она не стирает.
    pub fn remember(
        &mut self,
        operation: &Operation,
        kept: Kept,
        moment: Moment,
        limits: &OperationLimits,
    ) -> Vec<Kept> {
        if !kept.reply.is_final() {
            return vec![kept];
        }
        let same = self.answers.entry(operation.id.clone()).or_default();
        if same.iter().any(|one| one.project == operation.project) {
            return vec![kept];
        }
        self.weight += kept.weight;
        same.push(Stored {
            project: operation.project.clone(),
            fingerprint: operation.fingerprint,
            kept: as_repeated(kept),
            until: moment.now.saturating_add(limits.kept_for),
            event: moment.event,
            variant: match operation.based_on {
                BasedOn::Revision(variant, _) => Some(variant),
                BasedOn::Event(_) | BasedOn::StillOpen | BasedOn::Nothing => None,
            },
        });
        let key = (operation.id.clone(), operation.project.clone());
        self.order.push_back(key);
        self.forget_old(moment.now, limits)
    }

    /// Забывает всё, что старше срока или не помещается. Забытое отдаёт: освобождать большой ответ под замком незачем.
    #[must_use = "забытое освобождают вне замка"]
    pub fn forget_old(&mut self, now: Duration, limits: &OperationLimits) -> Vec<Kept> {
        let mut spent = Vec::new();
        while let Some(until) = self.next_deadline() {
            let is_over_limit = self.weight > limits.answers && self.order.len() > 1;
            if until > now && !is_over_limit {
                break;
            }
            let Some((id, project)) = self.order.pop_front() else {
                break;
            };
            let mut mark = Forgotten {
                key: short(&id),
                released: None,
                acted: None,
                has_done: false,
            };
            if let Some(same) = self.answers.get_mut(&id) {
                for gone in same.extract_if(.., |one| one.project == project) {
                    let reply = &gone.kept.reply;
                    if let Reply::Receipt(receipt) = reply {
                        mark.released = gone.variant.map(|variant| (variant, receipt.revision));
                        mark.has_done = true;
                    }
                    mark.acted = reply.acted_by(gone.event);
                    mark.has_done |= mark.acted.is_some();
                    self.weight -= gone.kept.weight;
                    spent.push(gone.kept);
                }
                if same.is_empty() {
                    self.answers.remove(&id);
                }
            }
            self.mark_forgotten(mark, limits.forgotten);
        }
        spent
    }

    fn mark_forgotten(&mut self, gone: Forgotten, most: usize) {
        if self.forgotten.insert(gone.key) {
            self.forgotten_order.push_back(gone);
        }
        while self.forgotten_order.len() > most {
            if let Some(old) = self.forgotten_order.pop_front() {
                self.forgotten.remove(&old.key);
                if let Some((variant, revision)) = old.released {
                    let edge = self.lost.released.entry(variant).or_insert(revision);
                    *edge = revision.max(*edge);
                }
                self.lost.acted = self.lost.acted.max(old.acted);
                self.lost.has_any |= old.has_done;
            }
        }
    }

    pub fn next_deadline(&self) -> Option<Duration> {
        let (id, project) = self.order.front()?;
        let mut same = self.answers.get(id)?.iter();
        let oldest = same.find(|one| one.project == *project)?;
        Some(oldest.until)
    }
}

/// Отдадут этот ответ только повтору, и отметку об этом ставят сразу: копировать квитанцию ради неё потом не придётся.
fn as_repeated(kept: Kept) -> Kept {
    let mut kept = kept;
    match &mut kept.reply {
        Reply::Receipt(receipt) => Arc::make_mut(receipt).repeated = true,
        Reply::Done(output) => {
            // У действия, которое правит документ, квитанция лежит внутри ответа. У остальных её нет.
            if output.pointer(REPEATED_IN_OUTPUT).is_some()
                && let Some(place) = Arc::make_mut(output).pointer_mut(REPEATED_IN_OUTPUT)
            {
                *place = true.into();
            }
        }
        Reply::Refused(_) => {}
    }
    kept
}

fn unknown_outcome(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::OutcomeUnknown)
        .because(reason)
        .in_field("operation")
}

/// Совпадение двух таких номеров безвредно: новой операции ответят «неизвестно», и клиент пришлёт её под
/// другим ключом.
fn short(id: &OperationId) -> u64 {
    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}
