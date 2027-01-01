//! Очередь одного клиента. Она ограничена, а клиента никто не ждёт.
use super::{Eyes, Posted, Subject, sight::Seen};
use protocol::{Event, EventBody, EventNumber, Gap, ProjectId, Renaming, Topic};
use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroUsize,
    sync::Arc,
};

pub(crate) struct Mailbox {
    topics: Vec<Topic>,
    /// Темы, которые закрыты с самой подписки и ещё не открывались: отзывать у них пока нечего.
    closed: Vec<Topic>,
    /// Темы, право на которые отозвали при этой подписке. Вернувшееся право их не открывает: подписываются заново.
    cut: Vec<Topic>,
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

/// Нужное не поместилось. Вместо него клиент получит разрыв, а само оно больше ни к чему.
pub(crate) struct Overflow {
    /// Копия того, что получит клиент, — для записи о потере. В куче: разрыв велик для ответа об ошибке.
    pub gap: Box<Gap>,
    pub lost: Vec<Posted>,
}

/// То же, но спрятать в событиях то, чего клиенту не видно, ещё предстоит. Большое событие при этом копируют, поэтому делают
/// это вне замка.
pub(crate) struct Unread {
    events: Vec<Seen>,
    rest: Batch,
}

impl Unread {
    pub fn into_batch(self) -> Batch {
        Batch {
            events: self.events.into_iter().map(Seen::into_event).collect(),
            ..self.rest
        }
    }
}

impl Mailbox {
    pub fn new(topics: Vec<Topic>, closed: Vec<Topic>) -> Self {
        Self {
            topics,
            closed,
            cut: Vec::new(),
            important: VecDeque::new(),
            latest: BTreeMap::new(),
            passing: BTreeMap::new(),
            weight: 0,
            thinned: 0,
            gap: None,
        }
    }

    /// Класть ли клиенту эту весть. Из отозванной темы приходит только своё.
    pub fn takes(&self, eyes: &Eyes<'_>, posted: &Posted) -> bool {
        eyes.is_for_him(posted, &self.topics)
            && (!self.cut.contains(&posted.event.body.topic()) || eyes.is_own(&posted.event))
    }

    /// Закрытая с подписки тема открылась: дальше она отзывается как все. Замечать это надо в тот же миг: открыть её может и
    /// временный ответ владельца, выдач не меняющий, а кончится он отзывом.
    pub fn notice_opened(&mut self, eyes: &Eyes<'_>) {
        let shut = eyes.closed_topics(&self.topics);
        self.closed.retain(|topic| shut.contains(topic));
    }

    /// Права стали у клиента другими: отозванные темы обрываются, а из очереди уходит всё, чего ему больше не видно.
    /// Вернувшееся до чтения право этого не возвращает. Отдаёт выброшенное, чтобы его освободили вне замка.
    pub fn revoke(&mut self, eyes: &Eyes<'_>) -> Vec<Posted> {
        let shut = eyes.closed_topics(&self.topics);
        for topic in &shut {
            if !self.closed.contains(topic) && !self.cut.contains(topic) {
                self.cut.push(*topic);
            }
        }
        self.notice_opened(eyes);
        let cut = &self.cut;
        let kept = |posted: &Posted| {
            let is_cut = cut.contains(&posted.event.body.topic());
            let seen = eyes
                .view(posted)
                .filter(|_| !is_cut || eyes.is_own(&posted.event));
            // Остаётся таким, каким виден сейчас: спрятанное теперь не покажется и потом.
            seen.map(|seen| Posted {
                event: seen.into_event(),
                ..posted.clone()
            })
        };
        let mut dropped = Vec::new();
        for posted in std::mem::take(&mut self.important) {
            match kept(&posted) {
                Some(kept) => self.important.push_back(kept),
                None => dropped.push(posted),
            }
        }
        for (subject, posted) in std::mem::take(&mut self.latest) {
            match kept(&posted) {
                Some(kept) => drop(self.latest.insert(subject, kept)),
                None => dropped.push(posted),
            }
        }
        for (number, posted) in std::mem::take(&mut self.passing) {
            match kept(&posted) {
                Some(kept) => drop(self.passing.insert(number, kept)),
                None => dropped.push(posted),
            }
        }
        self.weight -= dropped.iter().map(Posted::weight).sum::<usize>();
        dropped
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

    /// Открыт другой проект: непрочитанное о прежнем клиенту уже не нужно. Прежнюю очередь отдаёт, чтобы её освободили вне
    /// замка.
    pub fn replace_project(
        &mut self,
        project: ProjectId,
        number: EventNumber,
        renamings: Vec<Renaming>,
    ) -> Self {
        let topics = self.topics.clone();
        let cut = self.cut.clone();
        let next = Self {
            gap: Some(Gap {
                lost: None,
                topics: topics.clone(),
                resume_after: number,
                project: Some(project),
                renamed: None,
                renamings,
            }),
            cut,
            ..Self::new(topics, self.closed.clone())
        };
        std::mem::replace(self, next)
    }

    /// Кладёт событие и отвечает, не пришлось ли выбросить нужное.
    pub fn put(&mut self, posted: Posted, most: NonZeroUsize) -> Result<(), Overflow> {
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
                return Err(self.give_up(posted));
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
    fn give_up(&mut self, newest: Posted) -> Overflow {
        self.weight = 0;
        let resume_after = newest.event.number;
        let latest = std::mem::take(&mut self.latest).into_values();
        let waiting = self.important.drain(..).chain(latest);
        let given_up: Vec<Posted> = waiting.chain([newest]).collect();
        let mut lost = given_up.len() as u64;
        let topics = given_up.iter().map(|posted| posted.event.body.topic());
        let mut topics: Vec<Topic> = topics.collect();
        let mut is_counted = true;
        let mut project = None;
        let mut renamed = None;
        let mut renamings = Vec::new();
        if let Some(former) = self.gap.take() {
            is_counted = former.lost.is_some();
            lost += former.lost.unwrap_or(0);
            topics.extend(former.topics);
            project = former.project;
            renamed = former.renamed;
            renamings = former.renamings;
        }
        // Выброшенная весть о новой личности проекта не теряется: её назовёт сам разрыв.
        let mut latest_name = given_up
            .iter()
            .filter_map(|posted| match &posted.event.body {
                EventBody::ProjectRenamed { project } => Some(project.clone()),
                _ => None,
            });
        renamed = latest_name.next_back().or(renamed);
        topics.sort();
        topics.dedup();
        let gap = Gap {
            project,
            renamed,
            renamings,
            lost: is_counted.then_some(lost),
            topics,
            resume_after,
        };
        self.gap = Some(gap.clone());
        Overflow {
            gap: Box::new(gap),
            lost: given_up,
        }
    }

    /// Права сверяются здесь ещё раз: их могли отозвать, пока событие ждало.
    pub fn read(&mut self, most: usize, eyes: &Eyes<'_>, last: EventNumber) -> Unread {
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
        let rest = Batch {
            gap,
            events: Vec::new(),
            told_up_to: if has_more { told_up_to } else { last },
            thinned: std::mem::take(&mut self.thinned),
            has_more,
        };
        Unread { events, rest }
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
