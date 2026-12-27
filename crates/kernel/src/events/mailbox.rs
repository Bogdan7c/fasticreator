//! Очередь одного клиента. Она ограничена, а клиента никто не ждёт.
use super::{Eyes, Posted};
use protocol::{Event, EventNumber, Gap, Topic};
use std::{collections::VecDeque, num::NonZeroUsize, sync::Arc};

pub(crate) struct Mailbox {
    topics: Vec<Topic>,
    important: VecDeque<Posted>,
    /// Новости, у которых важна только последняя: доля работы, судьба кадра. Уступают место первыми.
    passing: VecDeque<Posted>,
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
    /// пропущенное было не для него или было мимолётным.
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
            passing: VecDeque::new(),
            weight: 0,
            thinned: 0,
            gap: None,
        }
    }

    pub fn topics(&self) -> &[Topic] {
        &self.topics
    }

    pub fn is_empty(&self) -> bool {
        self.gap.is_none() && self.important.is_empty() && self.passing.is_empty()
    }

    /// Клиент подписался с места, которого ядро уже не помнит.
    pub fn start_with(&mut self, gap: Gap) {
        self.gap = Some(gap);
    }

    /// Кладёт событие и отвечает, не пришлось ли выбросить важное.
    pub fn put(&mut self, posted: Posted, most: NonZeroUsize) -> Result<(), Gap> {
        let is_passing = posted.event.body.can_be_thinned();
        while self.weight + posted.weight() > most.get() {
            if let Some(old) = self.passing.pop_front() {
                self.weight -= old.weight();
                self.thinned += 1;
            } else if is_passing {
                self.thinned += 1;
                return Ok(());
            } else {
                return Err(self.give_up(&posted));
            }
        }
        self.weight += posted.weight();
        if is_passing {
            self.passing.push_back(posted);
        } else {
            self.important.push_back(posted);
        }
        Ok(())
    }

    /// Важное не помещается. Досказывать половину нет смысла: клиент перечитает снимок и пойдёт дальше.
    fn give_up(&mut self, newest: &Posted) -> Gap {
        self.weight = 0;
        let mut lost = 0;
        let mut topics: Vec<Topic> = Vec::new();
        for posted in self.important.drain(..).chain([newest.clone()]) {
            lost += 1;
            topics.push(posted.event.body.topic());
        }
        let mut is_counted = true;
        if let Some(former) = self.gap.take() {
            is_counted = former.lost.is_some();
            lost += former.lost.unwrap_or(0);
            topics.extend(former.topics);
        }
        topics.sort();
        topics.dedup();
        let gap = Gap {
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

    fn next(&mut self) -> Option<Posted> {
        let number = |queue: &VecDeque<Posted>| queue.front().map(|posted| posted.event.number);
        let passing_first = match (number(&self.important), number(&self.passing)) {
            (Some(important), Some(passing)) => passing < important,
            (important, _) => important.is_none(),
        };
        let next = if passing_first {
            self.passing.pop_front()
        } else {
            self.important.pop_front()
        }?;
        self.weight -= next.weight();
        Some(next)
    }
}
