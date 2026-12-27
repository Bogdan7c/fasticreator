//! Порядок счёта: каждый узел после всех, чей звук ему нужен сразу. Узлы, которые слышат выход только через
//! задержку, идут за ним.
use super::{Graph, GraphError, NodeKey, Origin, Passage, Source, Step, Wire};
use crate::node::Node;
use std::collections::BTreeMap;

pub(super) fn steps(graph: &Graph) -> Result<Vec<Step>, GraphError> {
    let mut nodes: BTreeMap<NodeKey, &Node> = BTreeMap::new();
    for (key, node) in &graph.nodes {
        if nodes.insert(*key, node).is_some() {
            return Err(GraphError::RepeatedNode(*key));
        }
    }
    let wired = wired(graph, &nodes)?;
    let mut walk = Walk {
        wired: &wired,
        marks: BTreeMap::new(),
        path: Vec::new(),
        order: Vec::new(),
    };
    walk.visit(graph.exit)?;
    // Узел может слышать выход только через задержку: тогда выход до него уже посчитан, а сам он — ещё нет.
    let mut next = 0;
    while next < walk.order.len() {
        let origins = delayed_origins(&wired, walk.order[next]);
        for origin in origins {
            walk.visit(origin)?;
        }
        next += 1;
    }
    let order = walk.order;
    let place_of = |key: NodeKey| order.iter().position(|known| *known == key);
    let steps = order.iter().map(|key| {
        let node = nodes.get(key).ok_or(GraphError::UnknownNode(*key))?;
        let wires = wired.get(key).into_iter().flatten().map(|link| {
            link.and_then(|(origin, passage)| {
                let source = match origin {
                    Origin::Entry => Source::Entry,
                    Origin::Node(key) => Source::Step(place_of(key)?),
                };
                Some(Wire { source, passage })
            })
        });
        Ok(Step {
            key: *key,
            node: (*node).clone(),
            wires: wires.collect(),
        })
    });
    steps.collect()
}

type Wired = BTreeMap<NodeKey, Vec<Option<(Origin, Passage)>>>;

/// Раскладывает соединения по входам узлов.
fn wired(graph: &Graph, nodes: &BTreeMap<NodeKey, &Node>) -> Result<Wired, GraphError> {
    let empty = nodes
        .iter()
        .map(|(key, node)| (*key, vec![None; node.inputs().len()]));
    let mut wired: Wired = empty.collect();
    if !nodes.contains_key(&graph.exit) {
        return Err(GraphError::UnknownNode(graph.exit));
    }
    for link in &graph.links {
        if let Origin::Node(from) = link.from
            && !nodes.contains_key(&from)
        {
            return Err(GraphError::UnknownNode(from));
        }
        let (Some(node), Some(wires)) = (nodes.get(&link.to), wired.get_mut(&link.to)) else {
            return Err(GraphError::UnknownNode(link.to));
        };
        let (node, port) = (*node, link.port);
        let Some(at) = node.inputs().iter().position(|known| known.id == port) else {
            return Err(GraphError::UnknownPort {
                node: link.to,
                port,
            });
        };
        if wires[at].replace((link.from, link.passage)).is_some() {
            return Err(GraphError::PortTaken {
                node: link.to,
                port,
            });
        }
    }
    for (key, node) in nodes {
        let ports = node.inputs().iter().zip(&wired[key]);
        if let Some((port, _)) = ports
            .into_iter()
            .find(|(port, wire)| port.is_required && wire.is_none())
        {
            return Err(GraphError::PortEmpty {
                node: *key,
                port: port.id,
            });
        }
    }
    Ok(wired)
}

fn origins(wired: &Wired, key: NodeKey, is_wanted: fn(Passage) -> bool) -> Vec<NodeKey> {
    let wires = wired.get(&key).into_iter().flatten().flatten();
    let nodes = wires.filter_map(|(origin, passage)| match origin {
        Origin::Node(from) if is_wanted(*passage) => Some(*from),
        _ => None,
    });
    nodes.collect()
}

fn instant_origins(wired: &Wired, key: NodeKey) -> Vec<NodeKey> {
    origins(wired, key, |passage| passage == Passage::Instant)
}

fn delayed_origins(wired: &Wired, key: NodeKey) -> Vec<NodeKey> {
    origins(wired, key, |passage| passage != Passage::Instant)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// Узел стоит на пути, который сейчас проходят.
    Open,
    Done,
}

struct Walk<'a> {
    wired: &'a Wired,
    marks: BTreeMap<NodeKey, Mark>,
    path: Vec<NodeKey>,
    order: Vec<NodeKey>,
}

impl Walk<'_> {
    /// Обходит всё, что узлу нужно сразу, и ставит его после этого.
    fn visit(&mut self, key: NodeKey) -> Result<(), GraphError> {
        match self.marks.get(&key) {
            Some(Mark::Done) => return Ok(()),
            Some(Mark::Open) => {
                let from = self.path.iter().position(|known| *known == key);
                let mut circle = self.path[from.unwrap_or(0)..].to_vec();
                circle.push(key);
                // Обход шёл против звука, а читать путь удобнее по ходу.
                circle.reverse();
                return Err(GraphError::Circle(circle));
            }
            None => {}
        }
        self.marks.insert(key, Mark::Open);
        self.path.push(key);
        for origin in instant_origins(self.wired, key) {
            self.visit(origin)?;
        }
        self.path.pop();
        self.marks.insert(key, Mark::Done);
        self.order.push(key);
        Ok(())
    }
}
