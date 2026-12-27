//! Граф причин: из-за чего появился кадр, работа или запись. Причин у каждого бывает несколько, и одна
//! работа бывает причиной многих, поэтому это граф, а не цепочка.
use crate::{
    ids::{EventId, Id},
    record::Record,
};
use std::collections::{HashMap, HashSet, VecDeque};

/// То, из чего складывается граф: запись журнала или её копия, прочитанная из файла.
pub trait Linked {
    fn event(&self) -> EventId;
    /// О чём запись.
    fn subjects(&self) -> impl Iterator<Item = Id>;
    /// Почему она появилась.
    fn causes(&self) -> impl Iterator<Item = Id>;
    /// Начало отрезка, который она закрывает.
    fn opening(&self) -> Option<EventId>;
}

impl Linked for Record {
    fn event(&self) -> EventId {
        self.id
    }

    fn subjects(&self) -> impl Iterator<Item = Id> {
        self.subjects()
    }

    fn causes(&self) -> impl Iterator<Item = Id> {
        self.causes()
    }

    fn opening(&self) -> Option<EventId> {
        self.opening()
    }
}

impl<Entry: Linked> Linked for &Entry {
    fn event(&self) -> EventId {
        (**self).event()
    }

    fn subjects(&self) -> impl Iterator<Item = Id> {
        (**self).subjects()
    }

    fn causes(&self) -> impl Iterator<Item = Id> {
        (**self).causes()
    }

    fn opening(&self) -> Option<EventId> {
        (**self).opening()
    }
}

#[derive(Clone, Debug, Default)]
struct Node {
    causes: Vec<Id>,
    effects: Vec<Id>,
    /// Записи о нём, а у самой записи — она сама.
    events: Vec<EventId>,
}

/// Связи, которые видны в прочитанных записях.
///
/// Запись «кадр 5 собран, причина — работа 7» связывает с работой и саму себя, и кадр 5. Запись, в свою
/// очередь, продолжает то, о чём она: от «работа 7 закончена» путь идёт к причинам самой работы.
#[derive(Clone, Debug, Default)]
pub struct CauseGraph {
    nodes: HashMap<Id, Node>,
    /// Все связи парами «причина, следствие»: повторная не добавляется дважды.
    links: HashSet<(Id, Id)>,
    /// Какая запись о чём. Отдельно от связей: причина предмета и запись о нём обе стоят со стороны причин,
    /// и по одной связи их не различить.
    subjects: HashSet<(EventId, Id)>,
}

impl CauseGraph {
    /// Граф занимает память сверх самих записей, и растёт она с их числом: на бюджет снимка он не
    /// рассчитан, поэтому его строят, когда читают, а не когда снимают.
    pub fn of(records: impl IntoIterator<Item = impl Linked, IntoIter: Clone>) -> Self {
        let records = records.into_iter();
        let mut graph = Self::default();
        // Сначала — кто о чём: без этого не отличить чужую причину от записи о самом предмете.
        for record in records.clone() {
            graph.add_subjects(&record);
        }
        for record in records {
            graph.add_causes(&record);
        }
        graph
    }

    /// Прямые причины: пусто — их нет в этих записях, а не «их не было».
    pub fn causes(&self, of: impl Into<Id>) -> &[Id] {
        self.nodes.get(&of.into()).map_or(&[], |node| &node.causes)
    }

    /// Что появилось прямо из-за него.
    pub fn effects(&self, of: impl Into<Id>) -> &[Id] {
        self.nodes.get(&of.into()).map_or(&[], |node| &node.effects)
    }

    /// Записи о нём. Пусто — на него только ссылаются: что с ним было, эти записи не знают.
    pub fn events(&self, of: impl Into<Id>) -> &[EventId] {
        self.nodes.get(&of.into()).map_or(&[], |node| &node.events)
    }

    /// Все причины, ближние раньше дальних, каждая один раз.
    pub fn origins(&self, of: impl Into<Id>) -> Vec<Id> {
        self.walk(of.into(), |node| &node.causes)
    }

    /// Всё, что выросло из него, ближнее раньше дальнего.
    pub fn consequences(&self, of: impl Into<Id>) -> Vec<Id> {
        self.walk(of.into(), |node| &node.effects)
    }

    /// Все связи парами «причина, следствие», без порядка.
    pub fn links(&self) -> impl Iterator<Item = (Id, Id)> {
        self.links.iter().copied()
    }

    fn add_subjects(&mut self, record: &impl Linked) {
        let number = record.event();
        let event = Id::from(number);
        self.node(event).events.push(number);
        for subject in record.subjects() {
            if self.subjects.insert((number, subject)) {
                self.connect(subject, event);
                self.node(subject).events.push(number);
            }
        }
    }

    fn add_causes(&mut self, record: &impl Linked) {
        let event = Id::from(record.event());
        for cause in record.causes() {
            self.connect(cause, event);
            for subject in record.subjects() {
                if subject != cause && !self.is_event_about(cause, subject) {
                    self.connect(cause, subject);
                }
            }
        }
        if let Some(opening) = record.opening() {
            self.connect(opening.into(), event);
        }
    }

    /// Причина ли это лишь на вид: предыдущая запись о том же предмете.
    fn is_event_about(&self, cause: Id, subject: Id) -> bool {
        matches!(cause, Id::Event(event) if self.subjects.contains(&(event, subject)))
    }

    fn connect(&mut self, cause: Id, effect: Id) {
        if self.links.insert((cause, effect)) {
            self.node(effect).causes.push(cause);
            self.node(cause).effects.push(effect);
        }
    }

    fn node(&mut self, id: Id) -> &mut Node {
        self.nodes.entry(id).or_default()
    }

    /// Обход в ширину. Начало в ответ не входит, даже если связи замыкаются на него.
    fn walk(&self, start: Id, next: impl Fn(&Node) -> &Vec<Id>) -> Vec<Id> {
        let mut seen = HashSet::from([start]);
        let mut waiting = VecDeque::from([start]);
        let mut found = Vec::new();
        while let Some(reached) = waiting.pop_front() {
            for id in self.nodes.get(&reached).into_iter().flat_map(&next) {
                if seen.insert(*id) {
                    found.push(*id);
                    waiting.push_back(*id);
                }
            }
        }
        found
    }
}
