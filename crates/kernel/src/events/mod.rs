//! Поток событий: один счёт на всех, память о важном для вернувшихся и своя очередь у каждого клиента.
mod mailbox;
mod sight;

pub use mailbox::Batch;

pub(crate) use mailbox::{Mailbox, Overflow, Unread};
pub(crate) use sight::Eyes;

use crate::{
    detail::{Shown, ToldRefusal},
    rights::Permit,
};
use protocol::{
    ClientId, Event, EventBody, EventNumber, Gap, JobId, OperationId, ProjectId, Renaming, Right,
    Topic, Value, VariantId,
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

/// Из-за кого и из-за чего.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cause {
    pub client: Option<ClientId>,
    pub operation: Option<OperationId>,
}

impl Cause {
    /// Решение самого ядра: истёк срок, закончилась его собственная работа.
    pub fn kernel() -> Self {
        Self::default()
    }

    pub fn client(client: ClientId) -> Self {
        Self {
            client: Some(client),
            operation: None,
        }
    }

    pub fn operation(client: ClientId, operation: OperationId) -> Self {
        Self {
            client: Some(client),
            operation: Some(operation),
        }
    }
}

/// То, о чём сессия хочет рассказать клиентам.
#[derive(Clone, Debug)]
pub struct News {
    pub cause: Cause,
    pub body: EventBody,
    /// Право сверх обычного для такого события: например, глубокая диагностика вместо сводной.
    pub also_needs: Option<Right>,
    /// Что показывает отказ, о котором новость.
    shown: Shown,
    /// Доля предела, которую новость занимает. Считают её заранее, до замка.
    weight: usize,
}

impl News {
    pub fn new(cause: Cause, body: EventBody) -> Self {
        Self {
            weight: weight_of(&body),
            cause,
            body,
            also_needs: None,
            shown: Shown::default(),
        }
    }

    /// Клиенту отказали.
    pub(crate) fn refused(cause: Cause, told: &ToldRefusal) -> Self {
        let refusal = Arc::clone(&told.refusal);
        Self {
            shown: told.shown.clone(),
            weight: told.weight,
            ..Self::new(cause, EventBody::Refused { refusal })
        }
    }

    pub fn needing(mut self, right: Right) -> Self {
        self.also_needs = Some(right);
        self
    }
}

/// Событие весит единицу и ещё по единице на каждый названный в нём объект.
fn weight_of(body: &EventBody) -> usize {
    1 + match body {
        EventBody::Edited { touched, .. } | EventBody::Undone { touched, .. } => touched.len(),
        EventBody::Reverted {
            touched, undone, ..
        } => touched.len() + undone.len(),
        _ => 0,
    }
}

/// Событие вместе с тем, кому его можно показать. В очередях лежит одно на всех.
#[derive(Clone)]
pub(crate) struct Posted {
    pub event: Arc<Event>,
    pub also_needs: Option<Right>,
    /// По какому праву это сделано. Отозвали его — подробностей не увидит и тот, кто заказывал.
    pub permit: Option<Permit>,
    pub shown: Shown,
    weight: usize,
}

/// О чём новость, если от каждой такой нужна только последняя.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Subject {
    Playback(VariantId),
    /// Окно у программы одно.
    Window,
    Job(JobId),
}

impl Posted {
    pub fn subject(&self) -> Option<Subject> {
        match &self.event.body {
            EventBody::Playback { variant, .. } => Some(Subject::Playback(*variant)),
            EventBody::WindowChanged { .. } => Some(Subject::Window),
            EventBody::Job { job } => Some(Subject::Job(job.id)),
            _ => None,
        }
    }

    /// Доля предела, которую занимает событие.
    pub const fn weight(&self) -> usize {
        self.weight
    }
}

pub(crate) struct Stream {
    last: EventNumber,
    /// С какого номера этот запуск начал счёт. Номер меньше — из другого запуска: таких здесь не выдавали.
    counted_from: EventNumber,
    /// Важное, от старого к новому.
    kept: VecDeque<Posted>,
    kept_weight: usize,
    /// Нынешнее состояние показа и каждой незаконченной работы. Остальное мимолётное после обрыва никому не
    /// нужно.
    latest: BTreeMap<Subject, Posted>,
    /// Последнее выброшенное из памяти по каждой теме.
    forgotten: BTreeMap<Topic, EventNumber>,
    /// Какой проект открыли последним и под каким номером.
    replaced: Option<(EventNumber, ProjectId)>,
    /// Как переименовали открытый проект последний раз. Само событие могут и забыть, а личность разрыв назовёт всегда.
    renamed: Option<(EventNumber, ProjectId)>,
    /// Последние переименования запуска, из всех проектов: их называет разрыв о смене проекта.
    renamings: VecDeque<Renaming>,
}

/// Сколько переименований помнить. Не настройка: это предел памяти, а клиенту нужны лишь те, что случились, пока он не
/// читал вестей. Записей копией столько подряд не бывает.
const RENAMINGS_KEPT: usize = 64;

impl Stream {
    pub fn new() -> Self {
        Self {
            last: EventNumber(0),
            counted_from: EventNumber(0),
            kept: VecDeque::new(),
            kept_weight: 0,
            latest: BTreeMap::new(),
            forgotten: BTreeMap::new(),
            replaced: None,
            renamed: None,
            renamings: VecDeque::new(),
        }
    }

    /// Считает дальше с `number`. Зовут до первого события.
    pub fn count_from(&mut self, number: EventNumber) {
        self.last = number;
        self.counted_from = number;
    }

    /// Выдан ли такой номер не этим запуском: счёт здесь начался позже него.
    pub fn is_before_counting(&self, number: EventNumber) -> bool {
        number < self.counted_from
    }

    /// Новости прежнего проекта к новому не относятся: их отдают, чтобы освободить вне замка. Номер достаётся самой перемене:
    /// событий под ним нет.
    pub fn replace_project(&mut self, project: ProjectId) -> (EventNumber, VecDeque<Posted>) {
        self.last = EventNumber(self.last.0 + 1);
        let former = std::mem::take(&mut self.kept);
        self.kept_weight = 0;
        self.latest.clear();
        self.replaced = Some((self.last, project));
        self.renamed = None;
        (self.last, former)
    }

    pub fn last(&self) -> EventNumber {
        self.last
    }

    /// Запоминает, чем был переименованный проект: в самой новости прежней личности нет.
    pub fn remember_renaming(&mut self, renaming: Renaming) {
        self.renamings.push_back(renaming);
        if self.renamings.len() > RENAMINGS_KEPT {
            self.renamings.pop_front();
        }
    }

    /// Переименования после `after`, по порядку.
    pub fn renamings_after(&self, after: EventNumber) -> Vec<Renaming> {
        let later = self.renamings.iter().filter(|own| own.at > after);
        later.cloned().collect()
    }

    /// Записывает новость. Вместе с ней отдаёт те, которым не осталось места.
    pub fn add(
        &mut self,
        news: News,
        permit: Option<Permit>,
        most_kept: usize,
    ) -> (Posted, Vec<Posted>) {
        self.last = EventNumber(self.last.0 + 1);
        if let EventBody::ProjectRenamed { project } = &news.body {
            self.renamed = Some((self.last, project.clone()));
        }
        let posted = Posted {
            event: Arc::new(Event {
                number: self.last,
                client: news.cause.client,
                operation: news.cause.operation,
                body: news.body,
            }),
            also_needs: news.also_needs,
            permit,
            shown: news.shown,
            weight: news.weight,
        };
        let subject = posted.subject();
        if !posted.event.body.can_be_thinned() {
            self.kept_weight += posted.weight();
            self.kept.push_back(posted.clone());
            // Работа закончилась: её прежнее состояние больше не нужно.
            if let Some(over) = subject {
                self.latest.remove(&over);
            }
        } else if let Some(subject) = subject {
            self.latest.insert(subject, posted.clone());
        }
        let mut forgotten = Vec::new();
        while self.kept_weight > most_kept
            && let Some(old) = self.kept.pop_front()
        {
            self.kept_weight -= old.weight();
            let topic = old.event.body.topic();
            self.forgotten.insert(topic, old.event.number);
            forgotten.push(old);
        }
        (posted, forgotten)
    }

    /// Показ каждого варианта, каким он был в последней новости.
    pub fn playback(&self) -> impl Iterator<Item = (VariantId, &Value)> {
        let latest = self.latest.values();
        latest.filter_map(|posted| match &posted.event.body {
            EventBody::Playback { variant, state } => Some((*variant, state)),
            _ => None,
        })
    }

    /// Показывать эту ветку больше нечего.
    pub fn forget_playback(&mut self, variant: VariantId) {
        self.latest.remove(&Subject::Playback(variant));
    }

    /// Важное и нынешние состояния после `after`, по порядку и из всех тем сразу: среди чужих может лежать и
    /// адресованное самому клиенту. Если что-то нужное уже забыто, ничего не досказывает: состояние придётся
    /// перечитать целиком, и старые события его только запутали бы.
    pub fn after(&self, after: EventNumber, topics: &[Topic]) -> Result<Vec<&Posted>, Gap> {
        // Номер из будущего или из времён до начала счёта бывает у того, кто помнит другой запуск ядра.
        let is_foreign = after > self.last || self.is_before_counting(after);
        // Перемены в своих правах важны любому, а лежат они среди вестей о клиентах.
        let mut needed = topics.to_vec();
        needed.push(Topic::Clients);
        needed.sort();
        needed.dedup();
        let is_forgotten = |topic: &Topic| {
            let forgotten = self.forgotten.get(topic);
            forgotten.is_some_and(|number| *number > after)
        };
        let replaced = self.replaced.as_ref();
        let replaced = replaced.filter(|(number, _)| is_foreign || *number > after);
        let renamed = self.renamed.as_ref();
        let renamed = renamed.filter(|(number, _)| is_foreign || *number > after);
        if is_foreign || replaced.is_some() || needed.iter().any(is_forgotten) {
            // Чужой номер ни с чем здесь не сравнить: называют всё, что помнят.
            let since = if is_foreign { EventNumber(0) } else { after };
            let renamings = replaced.map(|_| self.renamings_after(since));
            return Err(Gap {
                project: replaced.map(|(_, project)| project.clone()),
                renamed: renamed.map(|(_, project)| project.clone()),
                renamings: renamings.unwrap_or_default(),
                lost: None,
                topics: needed,
                resume_after: self.last,
            });
        }
        let missed = self.kept.iter().chain(self.latest.values());
        let missed = missed.filter(|posted| posted.event.number > after);
        let mut missed: Vec<&Posted> = missed.collect();
        missed.sort_by_key(|posted| posted.event.number);
        Ok(missed)
    }
}
