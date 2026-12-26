//! Граф причин: из-за чего появился кадр, работа или запись. Причин у каждого бывает несколько, и одна
//! работа бывает причиной многих, поэтому это граф, а не цепочка.
use crate::{
    ids::{EventId, Id},
    record::Record,
};
use std::collections::{HashMap, HashSet, VecDeque};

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
}

impl CauseGraph {
    pub fn of(records: &[Record]) -> Self {
        let mut graph = Self::default();
        // Сначала — кто о чём: без этого не отличить чужую причину от записи о самом предмете.
        for record in records {
            graph.add_subjects(record);
        }
        for record in records {
            graph.add_causes(record);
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

    fn add_subjects(&mut self, record: &Record) {
        let event = Id::from(record.id);
        self.node(event).events.push(record.id);
        for subject in record.subjects() {
            if self.connect(subject, event) {
                self.node(subject).events.push(record.id);
            }
        }
    }

    fn add_causes(&mut self, record: &Record) {
        let event = Id::from(record.id);
        for cause in record.causes() {
            self.connect(cause, event);
            for subject in record.subjects() {
                let is_about_subject = self.links.contains(&(subject, cause));
                if subject != cause && !is_about_subject {
                    self.connect(cause, subject);
                }
            }
        }
        if let Some(opening) = record.opening() {
            self.connect(opening.into(), event);
        }
    }

    /// Новая ли это связь.
    fn connect(&mut self, cause: Id, effect: Id) -> bool {
        let is_new = self.links.insert((cause, effect));
        if is_new {
            self.node(effect).causes.push(cause);
            self.node(cause).effects.push(effect);
        }
        is_new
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
