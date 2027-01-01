//! Что нарисовано с отмеченного места: им дописывают в дерево доступности то, что известно строке, а не каждому управлению в ней.
use egui::{
    Context, Id, LayerId,
    accesskit::{Node, NodeId, Role},
};

/// Сколько управлений в каждом слое уже нарисовано.
pub(super) struct Mark(Vec<(LayerId, usize)>);

impl Mark {
    /// `None` — дерева доступности никто не ждёт, и дописывать некуда.
    pub(super) fn now(context: &Context) -> Option<Self> {
        context.viewport(|seen| {
            seen.this_pass.accesskit_state.as_ref()?;
            let layers = seen.this_pass.widgets.layers();
            Some(Self(
                layers.map(|(layer, own)| (*layer, own.len())).collect(),
            ))
        })
    }

    /// Обходит всё, на что можно нажать и что нарисовано с тех пор, вместе со всплывшими меню.
    pub(super) fn each_new(&self, context: &Context, mut write: impl FnMut(&mut Node)) {
        let drawn_in = |layer: &LayerId| {
            let known = self.0.iter().find(|(own, _)| own == layer);
            known.map_or(0, |(_, count)| *count)
        };
        let new: Vec<Id> = context.viewport(|seen| {
            let Some(tree) = &seen.this_pass.accesskit_state else {
                return Vec::new();
            };
            let layers = seen.this_pass.widgets.layers();
            let newer = layers.flat_map(|(layer, own)| own.iter().skip(drawn_in(layer)));
            let pressable = newer.filter(|own| own.sense.interactive());
            let ids = pressable.map(|own| own.id);
            ids.filter(|id| tree.nodes.contains_key(id)).collect()
        });
        for id in new {
            context.accesskit_node_builder(id, &mut write);
        }
    }
}

/// Последняя подпись с этими словами, уже нарисованная в этом кадре.
pub(super) fn label(context: &Context, words: &str) -> Option<NodeId> {
    context.viewport(|seen| {
        let tree = seen.this_pass.accesskit_state.as_ref()?;
        let layers = seen.this_pass.widgets.layers();
        let drawn = layers.flat_map(|(_, own)| own.iter().rev());
        let mut labels = drawn.filter(|own| {
            let node = tree.nodes.get(&own.id);
            node.is_some_and(|node| node.role() == Role::Label && node.value() == Some(words))
        });
        // Узел дерева egui называет тем же числом, что и виджет.
        Some(NodeId(labels.next()?.id.value()))
    })
}
