//! Новости: подписка, их очередь и защита от повторов при переподписке.
use protocol::{Event, EventNumber, Gap, ProjectId, Topic};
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
    /// `None` — подписки ещё не было, или ядро теперь другое.
    told_up_to: Option<EventNumber>,
    /// До какого события программа сама знает, какой проект открыт: с начала подписки, по положению дел, по ответу на своё
    /// открытие, по прочитанному разрыву о смене. Рассказанное библиотеке сюда не идёт: программа могла это не читать.
    known: Option<EventNumber>,
    /// Рассказано о смене проекта: случилась она не позже этого события. Дошла ли до программы, видно по `known`.
    switched: Option<EventNumber>,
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

    /// Что программа видела последним: это называют в действии вне документа, и по этому ядро отказывает тому, кто посылал
    /// его до смены проекта. Пока о смене знает только библиотека, называют то, что программа знала до неё: иначе её дело
    /// легло бы в проект, которого она не видела.
    pub fn seen(&self) -> Option<EventNumber> {
        if self.switched > self.known {
            self.known
        } else {
            self.told_up_to.max(self.known)
        }
    }

    /// Программа сама увидела, что открыто к этому событию. Подписку это не двигает: события она всё равно услышит.
    pub fn program_knows(&mut self, up_to: EventNumber) {
        self.known = self.known.max(Some(up_to));
    }

    pub fn project_switched(&mut self, not_later_than: EventNumber) {
        self.switched = self.switched.max(Some(not_later_than));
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

    pub fn has_begun(&mut self, event: EventNumber) {
        self.is_changing = false;
        // Первая подписка: что было до неё, не спрашивали.
        self.told_up_to.get_or_insert(event);
        self.known.get_or_insert(event);
        for start in self.wanted.values_mut() {
            start.get_or_insert(event);
        }
    }

    /// Другое ядро: счёт событий у него свой.
    pub fn start_over(&mut self) {
        self.told_up_to = None;
        self.known = None;
        self.switched = None;
        self.heard.clear();
        for start in self.wanted.values_mut() {
            *start = None;
        }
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
        let start = self.wanted.get(&event.body.topic()).copied().flatten();
        let is_wanted = start.is_some_and(|start| event.number > start);
        is_wanted && self.heard.insert(event.number)
    }
}

/// Непрочитанные новости. Переполнилась — вместо них остаётся разрыв.
#[derive(Debug)]
pub(super) struct Queue {
    waiting: VecDeque<News>,
    most: usize,
}

impl Queue {
    pub fn new(most: usize) -> Self {
        Self {
            waiting: VecDeque::new(),
            most: most.max(1),
        }
    }

    pub fn pop(&mut self) -> Option<News> {
        self.waiting.pop_front()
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
        let mut resume_after = EventNumber(0);
        let mut project: Option<ProjectId> = None;
        let mut back = None;
        for news in self.waiting.drain(..) {
            match news {
                News::Event(event) => {
                    lost = lost.map(|lost| lost + 1);
                    topics.insert(event.body.topic());
                    resume_after = resume_after.max(event.number);
                }
                News::Gap(gap) => {
                    lost = lost.zip(gap.lost).map(|(lost, more)| lost + more);
                    topics.extend(gap.topics);
                    resume_after = resume_after.max(gap.resume_after);
                    project = gap.project.or(project);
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
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{EventBody, Revision, VariantId};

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

    /// Смену проекта, о которой знает только библиотека, за увиденную программой не выдают.
    #[test]
    fn a_switch_the_program_has_not_seen_is_not_counted_as_seen() {
        let mut listening = Listening::default();
        listening.has_begun(EventNumber(1));
        listening.is_told(EventNumber(4));
        assert_eq!(listening.seen(), Some(EventNumber(4)));
        // Своё открытие стало событием 6, чужое — 9, а рассказано уже по 12.
        listening.program_knows(EventNumber(6));
        listening.project_switched(EventNumber(6));
        listening.project_switched(EventNumber(9));
        listening.is_told(EventNumber(12));
        assert_eq!(listening.seen(), Some(EventNumber(6)));
        // Прочитала разрыв или положение дел — дальше считается всё рассказанное.
        listening.program_knows(EventNumber(9));
        assert_eq!(listening.seen(), Some(EventNumber(12)));
        // Другое ядро считает события заново.
        listening.start_over();
        assert_eq!(listening.seen(), None);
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
