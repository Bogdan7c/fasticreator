//! Управления нынешнего кадра, какими их рассказывает дерево доступности.
use crate::widgets::deed;
use egui::{
    Context, Id, Rect,
    accesskit::{Node, Role},
};
use protocol::{
    ObjectId,
    window::{ControlKind, FindControls, ShownControl},
};
use std::collections::HashMap;

/// Управление, нарисованное в этом кадре.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct OnScreen {
    pub(super) id: Id,
    /// Где оно целиком. Часть бывает и за краем прокрутки.
    pub(super) place: Rect,
    pub(super) is_visible: bool,
    pub(super) told: ShownControl,
}

/// Управления, которыми делают `wanted`, в порядке рисования.
pub(super) fn drawn(context: &Context, wanted: &FindControls) -> Vec<OnScreen> {
    let object = wanted.object.as_ref().map(ToString::to_string);
    context.viewport(|seen| {
        let Some(tree) = &seen.this_pass.accesskit_state else {
            return Vec::new();
        };
        let layers = seen.this_pass.widgets.layers();
        let places: HashMap<Id, (Rect, Rect)> = layers
            .flat_map(|(_, own)| {
                own.iter()
                    .map(|own| (own.id, (own.rect, own.interact_rect)))
            })
            .collect();
        let named = tree.nodes.iter().filter_map(|(id, node)| {
            let author = node.author_id()?;
            let is_wanted = deed::named(author).contains(&wanted.operation);
            let circles = deed::circles(author);
            let mut whom = circles.iter().flatten();
            let is_about = object.as_ref().is_none_or(|one| whom.any(|own| own == one));
            let is_there = match &wanted.panel {
                Some(panel) => deed::panel(author) == Some(panel.as_str()),
                None => true,
            };
            if !(is_wanted && is_about && is_there) {
                return None;
            }
            let (place, shown) = *places.get(id)?;
            Some(OnScreen {
                id: *id,
                place,
                is_visible: shown.is_positive(),
                told: told(node, author, circles),
            })
        });
        let mut found: Vec<OnScreen> = named.collect();
        // Дерево порядка не помнит, а человек читает сверху вниз.
        found.sort_by(|one, other| {
            let corner = |own: &OnScreen| (own.place.top(), own.place.left());
            let ((top, left), (other_top, other_left)) = (corner(one), corner(other));
            top.total_cmp(&other_top).then(left.total_cmp(&other_left))
        });
        found
    })
}

fn told(node: &Node, author: &str, circles: Vec<Vec<String>>) -> ShownControl {
    let objects = circles.into_iter().flatten();
    let mut objects: Vec<ObjectId> = objects.filter_map(|own| own.parse().ok()).collect();
    let mut known = Vec::new();
    objects.retain(|own| {
        let is_new = !known.contains(own);
        known.push(own.clone());
        is_new
    });
    ShownControl {
        panel: deed::panel(author).map(str::to_owned),
        label: node.label().map(str::to_owned),
        kind: kind_of(node.role()),
        objects,
        is_enabled: !node.is_disabled(),
    }
}

const fn kind_of(role: Role) -> ControlKind {
    match role {
        Role::Button | Role::MenuItem | Role::Link => ControlKind::Button,
        Role::CheckBox | Role::RadioButton | Role::Switch => ControlKind::Switch,
        Role::ComboBox => ControlKind::List,
        Role::Slider => ControlKind::Slider,
        Role::SpinButton => ControlKind::Number,
        Role::TextInput | Role::MultilineTextInput => ControlKind::Text,
        _ => ControlKind::Area,
    }
}
