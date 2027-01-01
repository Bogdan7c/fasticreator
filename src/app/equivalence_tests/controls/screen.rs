//! Всё, на что в окне можно нажать, каким его рассказывает дерево доступности: им же пользуются чтецы экрана.
use crate::{app::editing_tests::Window, widgets::deed};
use egui::{Context, LayerId, Pos2, Rect, accesskit::Role};
use egui_kittest::{Node, kittest::NodeT as _};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Control {
    pub(super) role: Role,
    pub(super) label: String,
    /// Имена языка, до которых оно доводит, как оно само о себе говорит.
    pub(super) deeds: Vec<String>,
    pub(super) place: Rect,
    pub(super) is_enabled: bool,
    pub(super) is_folded: bool,
    /// Дойдёт ли до него щелчок: его не закрывает ни другое окошко, ни вопрос, на который ждут ответа.
    pub(super) is_reachable: bool,
    /// В каком слое нарисовано: в самой панели или в открытом меню.
    layer: Option<LayerId>,
}

/// По чему узнают управление в другом кадре. Место не в счёт: строки двигаются.
pub(super) type Key = (String, String, Option<LayerId>);

impl Control {
    pub(super) fn middle(&self) -> Pos2 {
        self.place.center()
    }

    /// Как о нём говорить человеку.
    pub(super) fn told(&self) -> String {
        format!("{:?} «{}»", self.role, self.label)
    }

    pub(super) fn key(&self) -> Key {
        (format!("{:?}", self.role), self.label.clone(), self.layer)
    }

    /// Вид и подпись без чисел: «Rotation: 5°» и «Rotation: 0°» — одна и та же ручка.
    pub(super) fn plain(&self) -> String {
        let mut label = String::new();
        // Код своего эффекта лежит в файлах, и какой из эффектов открыли, не важно.
        if self.label.ends_with(SHADER) {
            return format!("{:?} «*{SHADER}»", self.role);
        }
        for letter in self.label.chars() {
            if !letter.is_ascii_digit() {
                label.push(letter);
            } else if !label.ends_with('#') {
                label.push('#');
            }
        }
        format!("{:?} «{label}»", self.role)
    }
}

const SHADER: &str = ".wgsl";

/// Виды, на которые не нажимают.
const fn is_quiet(role: Role) -> bool {
    matches!(
        role,
        Role::Label
            | Role::GenericContainer
            | Role::Window
            | Role::Unknown
            | Role::ScrollBar
            | Role::TextRun
            | Role::Pane
            | Role::Splitter
            | Role::Image
            | Role::ProgressIndicator
            | Role::Paragraph
    )
}

/// Управления в порядке дерева.
pub(super) fn controls(window: &Window) -> Vec<Control> {
    let mut found = Vec::new();
    gather(window.harness.root(), &mut found);
    let context = &window.harness.ctx;
    let layers = layers(context);
    for (own, node) in &mut found {
        let middle = own.middle();
        own.layer = layers.get(node).copied();
        own.is_reachable = own.layer.is_some_and(|layer| {
            context.memory(|memory| memory.allows_interaction(layer))
                && context.layer_id_at(middle) == Some(layer)
        });
    }
    let mut found: Vec<Control> = found.into_iter().map(|(own, _)| own).collect();
    let covered: Vec<usize> = (0..found.len())
        .filter(|own| is_covered(&found, *own))
        .collect();
    covered
        .into_iter()
        .for_each(|own| found[own].is_reachable = false);
    found
}

/// Безымянная подложка меню, посреди которой лежит кнопка: щелчок достанется кнопке.
fn is_covered(found: &[Control], own: usize) -> bool {
    let ground = &found[own];
    let is_nameless = ground.role == Role::Unknown && ground.label.is_empty();
    is_nameless
        && found[own + 1..]
            .iter()
            .any(|above| above.layer == ground.layer && above.place.contains(ground.middle()))
}

/// В каком слое нарисовано каждое управление.
fn layers(context: &Context) -> BTreeMap<u64, LayerId> {
    context.viewport(|seen| {
        let layers = seen.prev_pass.widgets.layers();
        let owned = layers.flat_map(|(layer, own)| own.iter().map(|one| (one.id.value(), *layer)));
        owned.collect()
    })
}

fn gather(node: Node<'_>, found: &mut Vec<(Control, u64)>) {
    let own = node.accesskit_node();
    let deeds = deed::named(own.author_id().unwrap_or_default());
    // Полотно таймлайна и кадра вида не называет, но дело у него есть.
    let is_control = !is_quiet(own.role()) || !deeds.is_empty();
    // Без места на экране остаётся то, что в этом кадре только измерили.
    if is_control && own.bounding_box().is_some() {
        let control = Control {
            role: own.role(),
            label: own.label().unwrap_or_default(),
            deeds,
            place: node.rect(),
            is_enabled: !own.is_disabled(),
            is_folded: own.data().is_expanded() == Some(false),
            is_reachable: false,
            layer: None,
        };
        found.push((control, own.locate().0.0));
    }
    for child in node.children() {
        gather(child, found);
    }
}

/// Управления, которых до этого не было: открылось меню или список. Строка меню бывает подписана так же, как что-то в панели, поэтому одинаковые считают.
pub(super) fn appeared(before: &[Control], now: Vec<Control>) -> Vec<Control> {
    let mut known: HashMap<Key, usize> = HashMap::new();
    for own in before {
        *known.entry(own.key()).or_default() += 1;
    }
    let mut is_new = |own: &Control| match known.get_mut(&own.key()) {
        Some(left) if *left > 0 => {
            *left -= 1;
            false
        }
        _ => true,
    };
    now.into_iter().filter(|own| is_new(own)).collect()
}
