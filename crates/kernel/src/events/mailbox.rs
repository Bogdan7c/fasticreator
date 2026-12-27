//! Очередь одного клиента. Она ограничена, а клиента никто не ждёт.
use super::{Eyes, Posted, Subject};
use protocol::{Event, EventNumber, Gap, ProjectId, Topic};
use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroUsize,
    sync::Arc,
};

pub(crate) struct Mailbox {
    topics: Vec<Topic>,
    important: VecDeque<Posted>,
    /// Нынешнее состояние показа и каждой работы. Молча его не выбрасывают: следующего может и не быть, и клиент
    /// навсегда остался бы с прежним.
    latest: BTreeMap<Subject, Posted>,
    /// Судьба кадров, замеры и состояния, после которых пришли новые. Уступают место первыми.
    passing: BTreeMap<EventNumber, Posted>,
    weight: usize,
    thinned: u64,
    /// Всегда старше того, что лежит в очередях.
    gap: Option<Gap>,
}

/// Прочитанное клиентом за один раз. Начинать надо с `gap`: он старше событий.
#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    pub gap: Option<Gap>,
    pub events: Vec<Arc<Event>>,
    /// До этого номера клиенту рассказано всё, что ему положено. Если в номерах дырка, а `gap` пуст, то
    /// пропущенное было не для него или было мимолётным. Клиенту за каналом это говорит
    /// [`Told`](protocol::Told).
    pub told_up_to: EventNumber,
    /// Сколько мимолётных новостей выброшено: клиент не успевал.
    pub thinned: u64,
    pub has_more: bool,
}

impl Mailbox {
    pub fn new(topics: Vec<Topic>) -> Self {
        Self {
            topics,
            important: VecDeque::new(),
            latest: BTreeMap::new(),
            passing: BTreeMap::new(),
            weight: 0,
            thinned: 0,
            gap: None,
        }
    }

    pub fn topics(&self) -> &[Topic] {
        &self.topics
    }

    pub fn is_empty(&self) -> bool {
        self.gap.is_none()
            && self.important.is_empty()
            && self.latest.is_empty()
            && self.passing.is_empty()
    }

    /// Клиент подписался с места, которого ядро уже не помнит.
    pub fn start_with(&mut self, gap: Gap) {
        self.gap = Some(gap);
    }

    /// Открыт другой проект: непрочитанное о прежнем клиенту уже не нужно.
    pub fn replace_project(&mut self, project: ProjectId, number: EventNumber) {
        let topics = std::mem::take(&mut self.topics);
        *self = Self {
            gap: Some(Gap {
                lost: None,
                topics: topics.clone(),
                resume_after: number,
                project: Some(project),
            }),
            ..Self::new(topics)
        };
    }

    /// Кладёт событие и отвечает, не пришлось ли выбросить нужное.
    pub fn put(&mut self, posted: Posted, most: NonZeroUsize) -> Result<(), Gap> {
        let subject = posted.subject();
        if let Some(former) = subject.and_then(|subject| self.latest.remove(&subject)) {
            self.passing.insert(former.event.number, former);
        }
        let can_be_thinned = posted.event.body.can_be_thinned();
        while self.weight + posted.weight() > most.get() {
            if let Some((_, old)) = self.passing.pop_first() {
                self.weight -= old.weight();
                self.thinned += 1;
            } else if can_be_thinned && subject.is_none() {
                self.thinned += 1;
                return Ok(());
            } else {
                return Err(self.give_up(&posted));
            }
        }
        self.weight += posted.weight();
        match subject {
            _ if !can_be_thinned => self.important.push_back(posted),
            Some(subject) => {
                self.latest.insert(subject, posted);
            }
            None => {
                self.passing.insert(posted.event.number, posted);
            }
        }
        Ok(())
    }

    /// Нужное не помещается. Досказывать половину нет смысла: клиент перечитает снимок и пойдёт дальше.
    fn give_up(&mut self, newest: &Posted) -> Gap {
        self.weight = 0;
        let mut lost = 0;
        let mut topics: Vec<Topic> = Vec::new();
        let latest = std::mem::take(&mut self.latest).into_values();
        let waiting = self.important.drain(..).chain(latest);
        for posted in waiting.chain([newest.clone()]) {
            lost += 1;
            topics.push(posted.event.body.topic());
        }
        let mut is_counted = true;
        let mut project = None;
        if let Some(former) = self.gap.take() {
            is_counted = former.lost.is_some();
            lost += former.lost.unwrap_or(0);
            topics.extend(former.topics);
            project = former.project;
        }
        topics.sort();
        topics.dedup();
        let gap = Gap {
            project,
            lost: is_counted.then_some(lost),
            topics,
            resume_after: newest.event.number,
        };
        self.gap = Some(gap.clone());
        gap
    }

    /// Права сверяются здесь ещё раз: их могли отозвать, пока событие ждало.
    pub fn read(&mut self, most: usize, eyes: &Eyes<'_>, last: EventNumber) -> Batch {
        let gap = self.gap.take();
        let mut events = Vec::new();
        let mut told_up_to = gap.as_ref().map_or(EventNumber(0), |gap| gap.resume_after);
        while events.len() < most {
            let Some(posted) = self.next() else {
                break;
            };
            told_up_to = posted.event.number;
            events.extend(eyes.view(&posted));
        }
        let has_more = !self.is_empty();
        Batch {
            gap,
            events,
            told_up_to: if has_more { told_up_to } else { last },
            thinned: std::mem::take(&mut self.thinned),
            has_more,
        }
    }

    /// Три очереди читаются как одна, по порядку номеров.
    fn next(&mut self) -> Option<Posted> {
        let latest = self.latest.iter();
        let latest = latest.map(|(subject, posted)| (posted.event.number, *subject));
        let latest = latest.min();
        let important = self.important.front().map(|posted| posted.event.number);
        let passing = self.passing.keys().next().copied();
        let numbers = [important, passing, latest.map(|(number, _)| number)];
        let first = numbers.into_iter().flatten().min()?;
        let next = if important == Some(first) {
            self.important.pop_front()
        } else if passing == Some(first) {
            self.passing.remove(&first)
        } else {
            latest.and_then(|(_, subject)| self.latest.remove(&subject))
        }?;
        self.weight -= next.weight();
        Some(next)
    }
}
