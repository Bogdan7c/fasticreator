//! Граф узлов и его проверка.
//!
//! Проверенный граф знает порядок счёта и то, какие узлы можно слить в один шейдер. От частоты он не
//! зависит: задержки, хвост и прогрев в отсчётах считает [`Timing`](crate::Timing).
mod order;
#[cfg(test)]
mod tests;

use crate::node::{Length, Node, NodeKind, OnSilence, Over};
use property::Id;
use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;

/// Постоянный номер узла в графе: на него ссылаются соединения, автоматика и проект.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeKey(pub u32);

impl fmt::Display for NodeKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// Откуда идёт звук.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    /// Звук, который граф получил снаружи: клипы дорожки.
    Entry,
    Node(NodeKey),
}

/// Как звук доходит до входа.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Passage {
    /// Сразу. Круг из таких соединений невозможен: узлу понадобился бы собственный ответ.
    Instant,
    /// Через `by`. В начале звучания в задержке тишина. Только так узел слышит сам себя.
    Delayed {
        by: Length,
        /// За сколько затихает то, что ходит по кругу: по этому считаются прогрев и хвост.
        settles_in: Length,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub from: Origin,
    pub to: NodeKey,
    /// Вход узла `to`.
    pub port: Id,
    pub passage: Passage,
}

/// Граф, каким его описал человек.
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    pub nodes: Vec<(NodeKey, Node)>,
    pub links: Vec<Link>,
    /// Узел, звук которого уходит дальше.
    pub exit: NodeKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum GraphError {
    #[error("the graph has two nodes with the number {0}")]
    RepeatedNode(NodeKey),
    #[error("there is no node {0} in the graph")]
    UnknownNode(NodeKey),
    #[error("node {node} has no input `{port}`")]
    UnknownPort { node: NodeKey, port: Id },
    #[error("input `{port}` of node {node} already has a source: put a mixer before it")]
    PortTaken { node: NodeKey, port: Id },
    #[error("input `{port}` of node {node} is not connected")]
    PortEmpty { node: NodeKey, port: Id },
    /// Путь начинается и кончается одним и тем же узлом.
    #[error("nodes wait for each other in a circle: {}. Make one of these links delayed", shown(.0))]
    Circle(Vec<NodeKey>),
}

fn shown(path: &[NodeKey]) -> String {
    let names: Vec<_> = path.iter().map(ToString::to_string).collect();
    names.join(" -> ")
}

/// Источник входа внутри проверенного графа: узлы названы местом в порядке счёта.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Entry,
    Step(usize),
}

/// Соединённый вход.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wire {
    pub source: Source,
    pub passage: Passage,
}

/// Узел на своём месте в порядке счёта.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub key: NodeKey,
    pub node: Node,
    /// Провод каждого входа по порядку входов узла. `None` — вход молчит.
    pub wires: Vec<Option<Wire>>,
}

impl Step {
    fn linked(&self) -> impl Iterator<Item = Wire> + '_ {
        self.wires.iter().flatten().copied()
    }
}

/// Сливать ли соседние узлы в один шейдер. На звук не влияет.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Passes {
    /// Узел, который только меняет отсчёты соседа, считается вместе с ним.
    #[default]
    Fused,
    /// Каждый узел отдельным проходом: видно, что они передают друг другу.
    Separate,
}

/// Граф, который можно считать. Узлы, от которых выход не зависит, в него не попадают.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckedGraph {
    steps: Vec<Step>,
    exit: usize,
}

impl Graph {
    pub fn check(&self) -> Result<CheckedGraph, GraphError> {
        let steps = order::steps(self)?;
        let exit = steps.iter().position(|step| step.key == self.exit);
        let exit = exit.ok_or(GraphError::UnknownNode(self.exit))?;
        Ok(CheckedGraph { steps, exit })
    }
}

impl CheckedGraph {
    /// Узлы в порядке счёта.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Место выхода в порядке счёта.
    pub fn exit(&self) -> usize {
        self.exit
    }

    pub fn place_of(&self, key: NodeKey) -> Option<usize> {
        self.steps.iter().position(|step| step.key == key)
    }

    /// Звучит ли граф, даже когда на входе ничего нет.
    pub fn sounds_by_itself(&self) -> bool {
        let mut steps = self.steps.iter();
        steps.any(|step| step.node.kind() == NodeKind::Generator)
    }

    /// Нужен ли графу звук снаружи.
    pub fn hears_entry(&self) -> bool {
        self.wires().any(|(_, wire)| wire.source == Source::Entry)
    }

    /// Отвечает ли граф тишиной на долгую тишину.
    pub fn sleeps_on_silence(&self) -> bool {
        let mut steps = self.steps.iter();
        steps.all(|step| step.node.on_silence() == OnSilence::Sleeps)
    }

    /// Есть ли процессорный эталон у каждого узла.
    pub fn has_reference(&self) -> bool {
        self.steps.iter().all(|step| step.node.has_reference())
    }

    /// Все провода вместе с местом узла, в который они приходят.
    pub fn wires(&self) -> impl Iterator<Item = (usize, Wire)> + '_ {
        let steps = self.steps.iter().enumerate();
        steps.flat_map(|(place, step)| step.linked().map(move |wire| (place, wire)))
    }

    /// Проходы по порядку: в каждом — места узлов, которые считает один шейдер. Последний узел прохода
    /// отдаёт звук наружу, остальные нужны только ему.
    pub fn passes(&self, passes: Passes) -> Vec<Vec<usize>> {
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for place in 0..self.steps.len() {
            let mut group = Vec::new();
            if passes == Passes::Fused {
                for wire in self.steps[place].linked() {
                    let Source::Step(source) = wire.source else {
                        continue;
                    };
                    if self.melts_into(source, place)
                        && let Some(at) = groups.iter().position(|own| own.last() == Some(&source))
                    {
                        group.extend(groups.remove(at));
                    }
                }
            }
            group.sort_unstable();
            group.push(place);
            groups.push(group);
        }
        groups.sort_by_key(|group| group.last().copied());
        groups
    }

    /// Может ли узел `from` считаться прямо внутри узла `into`: его отсчёт нужен только там, только тот же
    /// самый и без сдвига.
    fn melts_into(&self, from: usize, into: usize) -> bool {
        let (source, target) = (&self.steps[from].node, &self.steps[into].node);
        let mut readers = self
            .wires()
            .filter(|(_, wire)| wire.source == Source::Step(from));
        let is_only_reader = matches!(
            (readers.next(), readers.next()),
            (Some((place, wire)), None) if place == into && wire.passage == Passage::Instant
        );
        let ports = target.inputs().iter().zip(&self.steps[into].wires);
        let reads_back = ports
            .filter(|(_, wire)| wire.is_some_and(|wire| wire.source == Source::Step(from)))
            .any(|(port, _)| port.history > 0);
        is_only_reader
            && from != self.exit
            && !reads_back
            && source.over() == Over::Frames
            && target.over() == Over::Frames
            && target.lookahead().is_none()
            && self.arrives_together(into)
    }

    /// Точно ли все входы узла приходят без выравнивания, какой бы ни была частота.
    fn arrives_together(&self, place: usize) -> bool {
        let instant = || {
            let wires = self.steps[place].linked();
            wires.filter(|wire| wire.passage == Passage::Instant)
        };
        instant().count() == 1 || instant().all(|wire| self.is_undelayed(wire.source))
    }

    fn is_undelayed(&self, source: Source) -> bool {
        let Source::Step(place) = source else {
            return true;
        };
        let step = &self.steps[place];
        step.node.latency().is_none()
            && step.node.lookahead().is_none()
            && step
                .linked()
                .filter(|wire| wire.passage == Passage::Instant)
                .all(|wire| self.is_undelayed(wire.source))
    }
}
