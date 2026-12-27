use super::*;
use crate::{
    library::built_in_node,
    time::SampleRate,
    timing::{Timing, TimingError, TimingRequest},
};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn node(key: u32, name: &str) -> (NodeKey, Node) {
    (NodeKey(key), built_in_node(id(name)).unwrap().clone())
}

fn link(from: u32, to: u32, port: &str) -> Link {
    Link {
        from: Origin::Node(NodeKey(from)),
        to: NodeKey(to),
        port: id(port),
        passage: Passage::Instant,
    }
}

fn from_entry(to: u32, port: &str) -> Link {
    Link {
        from: Origin::Entry,
        ..link(0, to, port)
    }
}

fn delayed(link: Link, frames: u32) -> Link {
    Link {
        passage: Passage::Delayed {
            by: Length::Frames(frames),
            settles_in: Length::Seconds(1.0),
        },
        ..link
    }
}

fn graph(nodes: Vec<(NodeKey, Node)>, links: Vec<Link>, exit: u32) -> Graph {
    Graph {
        nodes,
        links,
        exit: NodeKey(exit),
    }
}

fn keys(graph: &CheckedGraph) -> Vec<u32> {
    graph.steps().iter().map(|step| step.key.0).collect()
}

fn measured(graph: &CheckedGraph) -> Result<Timing, TimingError> {
    let peaks = |key: NodeKey, knob| {
        let mut steps = graph.steps().iter();
        let step = steps.find(|step| step.key == key).unwrap();
        crate::node::factory_signal(step.node.knob(knob).unwrap())
    };
    Timing::measure(
        graph,
        &TimingRequest {
            rate: SampleRate::new(48_000).unwrap(),
            channels: 2,
            shortest_block: 64,
            quiet: 1e-3,
            peaks: &peaks,
        },
    )
}

/// Генератор → усиление → сведение с дорожкой: порядок не зависит от того, как узлы перечислены.
fn chain() -> Graph {
    graph(
        vec![node(3, "mixer"), node(2, "gain"), node(1, "sine")],
        vec![
            link(2, 3, "first"),
            from_entry(3, "second"),
            link(1, 2, "input"),
        ],
        3,
    )
}

#[test]
fn nodes_are_counted_after_everything_they_hear() {
    let checked = chain().check().unwrap();
    assert_eq!(keys(&checked), [1, 2, 3]);
    assert_eq!(checked.exit(), 2);
    assert!(checked.sounds_by_itself() && checked.hears_entry() && checked.has_reference());
    assert!(!checked.sleeps_on_silence(), "синус звучит и сам");
    let mut with_spare = chain();
    with_spare.nodes.push(node(9, "sine"));
    let spare = with_spare.check().unwrap();
    assert_eq!(keys(&spare), [1, 2, 3], "ненужный узел не считается");
}

#[test]
fn an_instant_circle_is_refused_with_its_path() {
    let nodes = || vec![node(1, "gain"), node(2, "delay"), node(3, "mixer")];
    let forward = || {
        vec![
            from_entry(3, "first"),
            link(3, 1, "input"),
            link(1, 2, "input"),
        ]
    };
    let mut links = forward();
    links.push(link(2, 3, "second"));
    let refusal = graph(nodes(), links, 2).check().unwrap_err();
    let GraphError::Circle(path) = &refusal else {
        panic!("{refusal:?}");
    };
    assert_eq!(path.first(), path.last());
    assert_eq!(path.len(), 4);
    let shown = refusal.to_string();
    assert!(
        shown.contains("3 -> 1 -> 2 -> 3") || shown.contains("2 -> 3 -> 1 -> 2"),
        "{shown}"
    );

    // Тот же круг с задержкой разрешён, и длиннее неё блоков не бывает.
    let mut links = forward();
    links.push(delayed(link(2, 3, "second"), 480));
    let checked = graph(nodes(), links, 2).check().unwrap();
    assert_eq!(keys(&checked), [3, 1, 2]);
    assert_eq!(measured(&checked).unwrap().longest_block, 480);
}

#[test]
fn a_circle_shorter_than_a_block_is_refused() {
    let looped = |frames| {
        graph(
            vec![node(1, "mixer")],
            vec![
                from_entry(1, "first"),
                delayed(link(1, 1, "second"), frames),
            ],
            1,
        )
    };
    let timing = measured(&looped(63).check().unwrap());
    let needs = TimingError::CircleTooShort {
        node: NodeKey(1),
        needs: 64,
    };
    assert_eq!(timing, Err(needs));
    assert_eq!(
        measured(&looped(64).check().unwrap())
            .unwrap()
            .longest_block,
        64
    );
}

#[test]
fn wrong_connections_are_named() {
    let check = |links| graph(vec![node(1, "sine"), node(2, "gain")], links, 2).check();
    let (key, input) = (NodeKey(2), id("input"));
    assert_eq!(
        check(vec![]),
        Err(GraphError::PortEmpty {
            node: key,
            port: input
        })
    );
    assert_eq!(
        check(vec![link(1, 2, "input"), from_entry(2, "input")]),
        Err(GraphError::PortTaken {
            node: key,
            port: input
        })
    );
    assert_eq!(
        check(vec![link(1, 2, "side")]),
        Err(GraphError::UnknownPort {
            node: key,
            port: id("side")
        })
    );
    assert_eq!(
        check(vec![link(7, 2, "input")]),
        Err(GraphError::UnknownNode(NodeKey(7)))
    );
    let twice = graph(vec![node(1, "sine"), node(1, "gain")], vec![], 1);
    assert_eq!(twice.check(), Err(GraphError::RepeatedNode(NodeKey(1))));
    let nowhere = graph(vec![node(1, "sine")], vec![], 5);
    assert_eq!(nowhere.check(), Err(GraphError::UnknownNode(NodeKey(5))));
}

/// Слитый проход один, раздельных — по числу узлов; узел, который помнит прошлое, стоит отдельно.
#[test]
fn neighbours_melt_only_when_nothing_is_lost() {
    let checked = chain().check().unwrap();
    assert_eq!(checked.passes(Passes::Fused), [vec![0, 1, 2]]);
    assert_eq!(checked.passes(Passes::Separate), [[0], [1], [2]]);
    let remembering = graph(
        vec![node(1, "sine"), node(2, "delay"), node(3, "gain")],
        vec![link(1, 2, "input"), link(2, 3, "input")],
        3,
    );
    let remembering = remembering.check().unwrap();
    assert_eq!(remembering.passes(Passes::Fused), [[0], [1], [2]]);
    // Синус нужен двоим, а сглаживание читает соседние отсчёты: сливаются только усиление и сведение.
    let shared = graph(
        vec![
            node(1, "sine"),
            node(2, "gain"),
            node(3, "soften"),
            node(4, "mixer"),
        ],
        vec![
            link(1, 2, "input"),
            link(1, 3, "input"),
            link(2, 4, "first"),
            link(3, 4, "second"),
        ],
        4,
    );
    let shared = shared.check().unwrap();
    assert_eq!(
        shared.passes(Passes::Fused).len(),
        4,
        "сведение ждёт сглаживания"
    );
}

/// Одна ветвь опаздывает на 32 отсчёта: другую на столько же придерживает провод, а не отдельный узел.
#[test]
fn a_late_branch_is_met_by_a_longer_wire() {
    let parallel = graph(
        vec![node(1, "soften"), node(2, "gain"), node(3, "mixer")],
        vec![
            from_entry(1, "input"),
            from_entry(2, "input"),
            link(1, 3, "first"),
            link(2, 3, "second"),
            from_entry(3, "third"),
        ],
        3,
    );
    let checked = parallel.check().unwrap();
    let timing = measured(&checked).unwrap();
    assert_eq!(timing.latency, 32);
    let mixer = &timing.steps[checked.place_of(NodeKey(3)).unwrap()];
    assert_eq!((mixer.shift, &mixer.delays[..]), (32, &[0, 32, 32, 0][..]));
    let soften = &timing.steps[checked.place_of(NodeKey(1)).unwrap()];
    assert_eq!((soften.shift, soften.ahead, soften.delays[0]), (32, 32, 32));
    // Вход помнит столько, сколько нужно самому терпеливому читателю: сведению и сглаживанию с его прошлым.
    assert_eq!(timing.ring_length(&checked, Source::Entry, 100), 164);
}

#[test]
fn the_tail_of_a_delay_lasts_until_it_is_quiet() {
    let echo = graph(vec![node(1, "delay")], vec![from_entry(1, "input")], 1);
    let timing = measured(&echo.check().unwrap()).unwrap();
    // 0,35 в седьмой степени уже меньше тысячной: семь повторов по четверти секунды после первого.
    assert_eq!(timing.tail, crate::Lasting::Frames(8 * 12_000));
    assert_eq!(timing.warm_up, timing.tail);
}
