//! Узлы, которые приходят вместе с программой. Описаны они так же, как любые другие, но рядом с шейдером у
//! каждого есть процессорный эталон.
use crate::{
    node::{Node, NodeFiles},
    reference::KernelKind,
};
use property::Id;
use std::sync::LazyLock;

/// Файлы узла, вшитые в программу.
macro_rules! folder {
    ($folder:literal, $kernel:ident) => {
        (
            include_str!(concat!("../nodes/", $folder, "/node.toml")),
            include_str!(concat!("../nodes/", $folder, "/node.wgsl")),
            KernelKind::$kernel,
        )
    };
}

const FOLDERS: [(&str, &str, KernelKind); 19] = [
    folder!("sine", Sine),
    folder!("impulses", Impulses),
    folder!("gain", Gain),
    folder!("delay", Delay),
    folder!("soften", Soften),
    folder!("mixer", Mixer),
    folder!("pad", Pad),
    folder!("bass", Bass),
    folder!("bell", Bell),
    folder!("drum", Drum),
    folder!("impact", Impact),
    folder!("wind", Wind),
    folder!("filter", Filter),
    folder!("reverb", Reverb),
    folder!("echo", Echo),
    folder!("chorus", Chorus),
    folder!("saturate", Saturate),
    folder!("stereo", Stereo),
    folder!("duck", Duck),
];

static NODES: LazyLock<Vec<Node>> = LazyLock::new(|| {
    let nodes = FOLDERS.iter().filter_map(|(description, shader, kernel)| {
        match Node::built_in(NodeFiles::new(description, shader), *kernel) {
            Ok(node) => Some(node),
            Err(error) => {
                // Тест ниже не пропускает такие описания в сборку.
                debug_assert!(false, "встроенный узел описан с ошибкой: {error}");
                eprintln!("Встроенный узел звука пропущен: {error}");
                None
            }
        }
    });
    nodes.collect()
});

/// Все встроенные узлы.
pub fn built_in() -> &'static [Node] {
    &NODES
}

/// Встроенный узел по имени.
pub fn built_in_node(id: Id) -> Option<&'static Node> {
    NODES.iter().find(|node| node.id() == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_node_is_described_correctly() {
        assert_eq!(built_in().len(), FOLDERS.len());
        assert!(built_in().iter().all(Node::has_reference));
    }
}
