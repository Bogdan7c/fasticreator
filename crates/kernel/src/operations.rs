//! Память об ответах: повтор после обрыва получает прежний ответ, а не вторую правку.
use crate::{limits::OperationLimits, reasons};
use protocol::{OperationId, ProjectId, Receipt, Refusal, RefusalCode, Request, Revision, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    time::Duration,
};

/// Отпечаток просьбы: по нему повтор отличают от другого содержимого под тем же ключом. Живёт только в
/// памяти, поэтому рецепт можно менять.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// Операция, как её узнают при повторе.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub project: ProjectId,
    pub id: OperationId,
    pub fingerprint: Fingerprint,
    /// Версия документа, которую клиент видел. У действий вне документа её нет.
    pub based_on: Option<Revision>,
}

/// Чем закончилась операция.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Receipt(Box<Receipt>),
    /// Действие вне документа.
    Done(Value),
    Refused(Box<Refusal>),
}

impl Reply {
    fn repeated(mut self) -> Self {
        if let Self::Receipt(receipt) = &mut self {
            receipt.repeated = true;
        }
        self
    }

    /// Доля предела, которую занимает ответ.
    fn weight(&self) -> usize {
        match self {
            Self::Receipt(receipt) => 1 + receipt.touched.len() + receipt.created.len(),
            Self::Refused(refusal) => 1 + refusal.conflicts.len(),
            Self::Done(_) => 1,
        }
    }

    /// Версия, которую операция выпустила.
    fn revision(&self) -> Option<Revision> {
        match self {
            Self::Receipt(receipt) => Some(receipt.revision),
            Self::Done(_) | Self::Refused(_) => None,
        }
    }

    /// Отказ «сейчас не время» не запоминают: иначе повтор получал бы его вечно.
    fn is_final(&self) -> bool {
        !matches!(self, Self::Refused(refusal) if refusal.may_retry())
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
    /// Правка, которая смотрела на версию раньше этой, могла быть уже выполнена, и об этом больше ничто не напомнит.
    unsure_before: Option<Revision>,
}

struct Stored {
    project: ProjectId,
    fingerprint: Fingerprint,
    reply: Reply,
    until: Duration,
}

/// Операция, от которой осталась одна отметка.
#[derive(Clone, Copy)]
struct Forgotten {
    key: u64,
    released: Option<Revision>,
}

impl Operations {
    pub fn recall(
        &mut self,
        operation: &Operation,
        now: Duration,
        limits: &OperationLimits,
    ) -> Result<Recall, Refusal> {
        self.forget_old(now, limits);
        let same = self
            .answers
            .get(&operation.id)
            .map_or(&[][..], Vec::as_slice);
        let own = same.iter().find(|one| one.project == operation.project);
        if let Some(stored) = own {
            if stored.fingerprint == operation.fingerprint {
                return Ok(Recall::Repeated(stored.reply.clone().repeated()));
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
        let seen_and_edge = operation.based_on.zip(self.unsure_before);
        let could_be_done = seen_and_edge.is_some_and(|(seen, edge)| seen < edge);
        if could_be_done || self.forgotten.contains(&short(&operation.id)) {
            return Err(unknown_outcome(reasons::OPERATION_FORGOTTEN));
        }
        Ok(Recall::New)
    }

    pub fn remember(
        &mut self,
        operation: &Operation,
        reply: Reply,
        now: Duration,
        limits: &OperationLimits,
    ) {
        if !reply.is_final() {
            return;
        }
        let stored = Stored {
            project: operation.project.clone(),
            fingerprint: operation.fingerprint,
            reply,
            until: now.saturating_add(limits.kept_for),
        };
        self.weight += stored.reply.weight();
        let same = self.answers.entry(operation.id.clone()).or_default();
        match same.iter_mut().find(|one| one.project == stored.project) {
            Some(known) => {
                self.weight -= known.reply.weight();
                *known = stored;
            }
            None => {
                same.push(stored);
                let key = (operation.id.clone(), operation.project.clone());
                self.order.push_back(key);
            }
        }
        self.forget_old(now, limits);
    }

    pub fn forget_old(&mut self, now: Duration, limits: &OperationLimits) {
        while let Some(until) = self.next_deadline() {
            let is_over_limit = self.weight > limits.answers && self.order.len() > 1;
            if until > now && !is_over_limit {
                break;
            }
            let Some((id, project)) = self.order.pop_front() else {
                break;
            };
            let mut released = None;
            if let Some(same) = self.answers.get_mut(&id) {
                for gone in same.extract_if(.., |one| one.project == project) {
                    self.weight -= gone.reply.weight();
                    released = gone.reply.revision();
                }
                if same.is_empty() {
                    self.answers.remove(&id);
                }
            }
            let key = short(&id);
            self.mark_forgotten(Forgotten { key, released }, limits.forgotten);
        }
    }

    fn mark_forgotten(&mut self, gone: Forgotten, most: usize) {
        if self.forgotten.insert(gone.key) {
            self.forgotten_order.push_back(gone);
        }
        while self.forgotten_order.len() > most {
            if let Some(old) = self.forgotten_order.pop_front() {
                self.forgotten.remove(&old.key);
                self.unsure_before = self.unsure_before.max(old.released);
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
