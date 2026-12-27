//! Память об ответах: повтор после обрыва получает прежний ответ, а не вторую правку.
use crate::{limits::OperationLimits, reasons};
use protocol::{OperationId, ProjectId, Receipt, Refusal, RefusalCode, Request, Value};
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
type Key = (ProjectId, OperationId);

impl Operation {
    fn key(&self) -> Key {
        (self.project.clone(), self.id.clone())
    }
}

#[derive(Default)]
pub(crate) struct Operations {
    answers: HashMap<Key, Stored>,
    /// Те же ключи от старых к новым.
    order: VecDeque<Key>,
    weight: usize,
    forgotten: HashSet<u64>,
    forgotten_order: VecDeque<u64>,
}

struct Stored {
    fingerprint: Fingerprint,
    reply: Reply,
    until: Duration,
}

impl Operations {
    pub fn recall(
        &mut self,
        operation: &Operation,
        now: Duration,
        limits: &OperationLimits,
    ) -> Result<Recall, Refusal> {
        self.forget_old(now, limits);
        let key = operation.key();
        match self.answers.get(&key) {
            Some(stored) if stored.fingerprint == operation.fingerprint => {
                Ok(Recall::Repeated(stored.reply.clone().repeated()))
            }
            Some(_) => Err(Refusal::new(RefusalCode::OperationMismatch)
                .because(reasons::OPERATION_CHANGED)
                .in_field("operation")),
            None if self.forgotten.contains(&short(&key)) => {
                Err(Refusal::new(RefusalCode::OutcomeUnknown)
                    .because(reasons::OPERATION_FORGOTTEN)
                    .in_field("operation"))
            }
            None => Ok(Recall::New),
        }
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
        let key = operation.key();
        let stored = Stored {
            fingerprint: operation.fingerprint,
            reply,
            until: now.saturating_add(limits.kept_for),
        };
        self.weight += stored.reply.weight();
        match self.answers.insert(key.clone(), stored) {
            Some(replaced) => self.weight -= replaced.reply.weight(),
            None => self.order.push_back(key),
        }
        self.forget_old(now, limits);
    }

    pub fn forget_old(&mut self, now: Duration, limits: &OperationLimits) {
        while let Some(oldest) = self.order.front() {
            let is_overdue = self
                .answers
                .get(oldest)
                .is_none_or(|stored| stored.until <= now);
            let is_over_limit = self.weight > limits.answers && self.order.len() > 1;
            if !is_overdue && !is_over_limit {
                break;
            }
            let Some(key) = self.order.pop_front() else {
                break;
            };
            if let Some(stored) = self.answers.remove(&key) {
                self.weight -= stored.reply.weight();
            }
            self.mark_forgotten(short(&key), limits.forgotten);
        }
    }

    fn mark_forgotten(&mut self, key: u64, most: usize) {
        if self.forgotten.insert(key) {
            self.forgotten_order.push_back(key);
        }
        while self.forgotten_order.len() > most {
            if let Some(old) = self.forgotten_order.pop_front() {
                self.forgotten.remove(&old);
            }
        }
    }

    pub fn next_deadline(&self) -> Option<Duration> {
        let oldest = self.order.front()?;
        self.answers.get(oldest).map(|stored| stored.until)
    }
}

/// Совпадение двух таких номеров безвредно: новой операции ответят «неизвестно», и клиент пришлёт её под
/// другим ключом.
fn short(key: &Key) -> u64 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}
