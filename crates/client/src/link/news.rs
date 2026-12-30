//! Новости: подписка, их очередь и защита от повторов при переподписке.
use super::knowledge::{Basis, Knowledge};
use protocol::{Event, EventBody, EventNumber, Gap, ProjectId, Topic, Welcome};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Что нового.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum News {
    Event(Event),
    /// Часть событий потеряна. Названное в `topics` надо перечитать, дальше всё по порядку.
    Gap(Gap),
    /// Столько мимолётных новостей ядро выбросило: программа не успевала их читать. Перечитывать ничего не надо.
    Thinned(u64),
    /// Связь обрывалась и вернулась. `SamePlace` — ядро помнит клиента, и пропущенные события досказаны; иначе это новый
    /// клиент, а аренды, жесты и ответы на прежние операции остались в прошлом.
    Back(Return),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Return {
    SamePlace,
    Anew,
}

/// На что подписались.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscription {
    /// Подписка действует с этого события.
    pub from: EventNumber,
    /// Темы, на которые нет права: из них придёт только своё.
    pub closed: Vec<Topic>,
}

/// Что слушают и что уже услышано.
#[derive(Debug, Default)]
pub(super) struct Listening {
    /// Темы, о которых просила программа, и событие, после которого они ей нужны. `None` — после того, с которого начнётся
    /// подписка.
    wanted: BTreeMap<Topic, Option<EventNumber>>,
    /// Темы, нужные самой библиотеке: ответы владельца, ход работ.
    own: BTreeSet<Topic>,
    /// Что программа знает об открытом проекте.
    pub knowledge: Knowledge,
    /// `None` — ещё не представились.
    told_up_to: Option<EventNumber>,
    /// Рассказанное программе после `told_up_to`. Новая подписка начинает с него же, и часть событий приходит второй раз.
    heard: BTreeSet<EventNumber>,
    /// Подписка меняется: её повторы ещё впереди.
    is_changing: bool,
}

impl Listening {
    /// До какого события рассказано всё; с него же продолжают подписку.
    pub fn told_up_to(&self) -> Option<EventNumber> {
        self.told_up_to
    }

    /// Ответ на приветствие новой связи. `true` — это другой запуск ядра, чем прежде: номера прежнего здесь ничего не значат.
    pub fn meet(&mut self, welcome: &Welcome) -> bool {
        if self.knowledge.is_of(&welcome.session) {
            return false;
        }
        let had_another = self.knowledge.has_met_a_kernel();
        let (session, project) = (welcome.session.clone(), welcome.project.clone());
        self.knowledge.meet(session, project, welcome.event);
        // Подписываются с того, что назвало приветствие: смену, случившуюся между ним и подпиской, ядро расскажет разрывом.
        self.told_up_to = Some(welcome.event);
        self.heard.clear();
        for start in self.wanted.values_mut() {
            *start = Some(welcome.event);
        }
        had_another
    }

    /// Основание дела, которое программа готовит сейчас.
    pub fn basis(&self) -> Basis {
        self.knowledge.basis(self.told_up_to)
    }

    pub fn wants(&self, topic: Topic) -> bool {
        self.wanted.contains_key(&topic)
    }

    /// Темы, которые слушали и раньше, продолжаются с прежнего места: всё до `told_up_to` о них уже рассказано.
    pub fn set_wanted(&mut self, topics: &[Topic], after: Option<EventNumber>) {
        let former = std::mem::take(&mut self.wanted);
        let told = self.told_up_to;
        let start = |topic: &Topic| {
            let former = former.get(topic).copied().flatten();
            former
                .map(|former| told.map_or(former, |told| former.max(told)))
                .or(after)
        };
        self.wanted = topics.iter().map(|topic| (*topic, start(topic))).collect();
        // Нужное программе могло прийти, когда она его ещё не ждала.
        let earlier = self
            .told_up_to
            .zip(after)
            .map(|(told, after)| told.min(after));
        self.told_up_to = earlier.or(self.told_up_to);
    }

    pub fn wanted_topics(&self) -> Vec<Topic> {
        self.wanted.keys().copied().collect()
    }

    /// `false` — эта тема уже слушается.
    pub fn listen_too(&mut self, topic: Topic) -> bool {
        let is_heard = self.wants(topic) || self.own.contains(&topic);
        self.own.insert(topic);
        !is_heard
    }

    /// О чём просить ядро: темы программы вместе со своими.
    pub fn topics(&self) -> Vec<Topic> {
        let wanted = self.wanted.keys().copied();
        let all: BTreeSet<Topic> = wanted.chain(self.own.iter().copied()).collect();
        all.into_iter().collect()
    }

    pub fn is_changing(&mut self) {
        self.is_changing = true;
    }

    /// Подписка встала: `event` — последнее событие ядра. Отдаёт темы, которые просили с ещё не бывшего события: такой номер
    /// принесён из другого запуска, и слушать с него значило бы молча выбрасывать всё новое.
    pub fn has_begun(&mut self, event: EventNumber) -> Vec<Topic> {
        self.is_changing = false;
        self.told_up_to.get_or_insert(event);
        let mut ahead = Vec::new();
        for (topic, start) in &mut self.wanted {
            if start.is_some_and(|start| start > event) {
                ahead.push(*topic);
                *start = None;
            }
            start.get_or_insert(event);
        }
        ahead
    }

    pub fn is_told(&mut self, up_to: EventNumber) {
        self.jump_to(up_to);
        if !self.is_changing {
            self.heard.retain(|number| *number > up_to);
        }
    }

    pub fn jump_to(&mut self, event: EventNumber) {
        self.told_up_to = self.told_up_to.max(Some(event));
    }

    /// Нужно ли событие программе и впервые ли она его слышит.
    pub fn is_new(&mut self, event: &Event) -> bool {
        let start = match &event.body {
            // Новая личность проекта касается любой подписки: ядро шлёт её мимо тем.
            EventBody::ProjectRenamed { .. } => self.wanted.values().copied().flatten().min(),
            body => self.wanted.get(&body.topic()).copied().flatten(),
        };
        let is_wanted = start.is_some_and(|start| event.number > start);
        is_wanted && self.heard.insert(event.number)
    }
}

/// Непрочитанные новости. Переполнилась — вместо них остаётся разрыв.
#[derive(Debug)]
pub(super) struct Queue {
    waiting: VecDeque<News>,
    most: usize,
    /// До какого события рассказано: ниже этого номера разрыв не называет, даже если выброшены одни вести без номеров.
    told_up_to: EventNumber,
}

impl Queue {
    pub fn new(most: usize) -> Self {
        Self {
            waiting: VecDeque::new(),
            most: most.max(1),
            told_up_to: EventNumber(0),
        }
    }

    pub fn pop(&mut self) -> Option<News> {
        self.waiting.pop_front()
    }

    /// Счёт событий этого запуска ядра начинается для очереди с `event`.
    pub fn count_from(&mut self, event: EventNumber) {
        self.told_up_to = event;
    }

    pub fn is_told(&mut self, up_to: EventNumber) {
        self.told_up_to = self.told_up_to.max(up_to);
    }

    /// Всё недочитанное относилось к другому запуску ядра.
    pub fn forget_all(&mut self) {
        self.waiting.clear();
    }

    pub fn push(&mut self, news: News) {
        self.waiting.push_back(news);
        if self.waiting.len() > self.most {
            self.give_up();
        }
    }

    pub fn thinned(&mut self, count: u64) {
        if count == 0 {
            return;
        }
        if let Some(News::Thinned(known)) = self.waiting.back_mut() {
            *known += count;
        } else {
            self.push(News::Thinned(count));
        }
    }

    /// Программа не успевает. Досказывать половину нет смысла: она перечитает и пойдёт дальше.
    fn give_up(&mut self) {
        let mut lost = Some(0_u64);
        let mut topics = BTreeSet::new();
        let mut resume_after = self.told_up_to;
        let mut project: Option<ProjectId> = None;
        let mut renamed: Option<ProjectId> = None;
        let mut renamings = Vec::new();
        let mut back = None;
        for news in self.waiting.drain(..) {
            match news {
                News::Event(event) => {
                    if let EventBody::ProjectRenamed { project } = &event.body {
                        renamed = Some(project.clone());
                    }
                    lost = lost.map(|lost| lost + 1);
                    topics.insert(event.body.topic());
                    resume_after = resume_after.max(event.number);
                }
                News::Gap(gap) => {
                    lost = lost.zip(gap.lost).map(|(lost, more)| lost + more);
                    topics.extend(gap.topics);
                    resume_after = resume_after.max(gap.resume_after);
                    // Смена проекта отменяет прежнее переименование.
                    if gap.project.is_some() {
                        renamed = None;
                    }
                    // Следующая смена называет все записи заново, прежними с конца не дополняет.
                    if !gap.renamings.is_empty() {
                        renamings = gap.renamings;
                    }
                    project = gap.project.or(project);
                    renamed = gap.renamed.or(renamed);
                }
                News::Thinned(_) => {}
                News::Back(how) => back = Some(how),
            }
        }
        // О возвращении связи молчать нельзя: от него зависит, живы ли аренды и ключи.
        self.waiting.extend(back.map(News::Back));
        self.waiting.push_back(News::Gap(Gap {
            lost,
            topics: topics.into_iter().collect(),
            resume_after,
            project,
            renamed,
            renamings,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{Revision, VariantId};

    fn event(number: u64) -> Event {
        Event {
            number: EventNumber(number),
            client: None,
            operation: None,
            body: EventBody::Unsaved {
                variant: VariantId(1),
                revision: Revision(number),
            },
        }
    }

    #[test]
    fn unread_news_become_one_gap_that_counts_them_all() {
        let mut queue = Queue::new(3);
        queue.push(News::Back(Return::Anew));
        for number in 1..=9 {
            queue.push(News::Event(event(number)));
        }
        assert_eq!(queue.pop(), Some(News::Back(Return::Anew)));
        let Some(News::Gap(gap)) = queue.pop() else {
            panic!("ждали разрыва");
        };
        let mut lost = gap.lost.unwrap();
        while let Some(News::Event(_)) = queue.pop() {
            lost += 1;
        }
        assert_eq!((lost, gap.topics), (9, vec![Topic::Document]));
        assert!(gap.resume_after <= EventNumber(9));
    }

    /// О новой личности проекта программа слышит, на что бы ни подписалась, — но не о том, что было до подписки.
    #[test]
    fn a_new_identity_of_the_project_is_news_to_every_listener() {
        let renamed = |number| Event {
            body: EventBody::ProjectRenamed {
                project: protocol::ProjectId::new("copy").unwrap(),
            },
            ..event(number)
        };
        let mut silent = Listening::default();
        silent.has_begun(EventNumber(5));
        assert!(!silent.is_new(&renamed(6)), "не подписывалась ни на что");
        let mut listening = Listening::default();
        listening.set_wanted(&[Topic::Document], None);
        listening.has_begun(EventNumber(5));
        assert!(!listening.is_new(&renamed(4)));
        assert!(listening.is_new(&renamed(6)));
        assert!(!listening.is_new(&renamed(6)), "один раз");
    }

    /// Очередь переполнили вести без номера: разрыв всё равно называет, докуда рассказано, а не ноль — тот у ядра чужой и
    /// стоил бы лишнего разрыва.
    #[test]
    fn a_gap_without_events_still_names_how_far_the_story_went() {
        let mut queue = Queue::new(1);
        queue.is_told(EventNumber(40));
        queue.push(News::Back(Return::SamePlace));
        queue.push(News::Thinned(3));
        let back = queue.pop();
        let Some(News::Gap(gap)) = queue.pop() else {
            panic!("ждали разрыва после {back:?}");
        };
        assert_eq!(gap.resume_after, EventNumber(40));
    }

    /// Переподписка повторяет то, что уже слышали: программе это рассказывают один раз.
    #[test]
    fn a_changed_subscription_repeats_nothing_and_loses_nothing() {
        let mut listening = Listening::default();
        listening.set_wanted(&[Topic::Document], None);
        listening.has_begun(EventNumber(1));
        assert!(listening.is_new(&event(2)));
        listening.is_told(EventNumber(2));
        listening.is_changing();
        assert!(listening.is_new(&event(3)));
        listening.is_told(EventNumber(3));
        listening.has_begun(EventNumber(3));
        // Новая подписка началась со второго события.
        assert!(!listening.is_new(&event(3)));
        assert!(listening.is_new(&event(4)));
        listening.is_told(EventNumber(4));
        assert_eq!(listening.told_up_to(), Some(EventNumber(4)));
        // Новая тема просит давнее. Старая при этом не повторяется.
        listening.set_wanted(&[Topic::Document, Topic::Jobs], Some(EventNumber(2)));
        assert_eq!(listening.told_up_to(), Some(EventNumber(2)));
        listening.is_changing();
        listening.has_begun(EventNumber(4));
        assert!(!listening.is_new(&event(4)));
        assert!(listening.is_new(&event(5)));
    }
}
