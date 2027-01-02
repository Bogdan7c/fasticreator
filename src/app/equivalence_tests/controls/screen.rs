//! Всё, на что в окне можно нажать, каким его рассказывает дерево доступности: им же пользуются чтецы экрана.
use crate::{app::editing_tests::Window, widgets::deed};
use egui::{
    Context, Event, LayerId, Pos2, Rect,
    accesskit::{Action, ActionRequest, NodeId, Role, TreeId},
};
use egui_kittest::{Node, kittest::NodeT as _};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Control {
    pub(super) role: Role,
    pub(super) label: String,
    /// Имена языка, до которых оно доводит, как оно само о себе говорит.
    pub(super) deeds: Vec<String>,
    /// О ком оно: круги от ближнего к дальнему.
    pub(super) about: Vec<Vec<String>>,
    /// В какой панели оно стоит: `inspector/color`.
    pub(super) panel: Option<String>,
    pub(super) place: Rect,
    pub(super) is_enabled: bool,
    pub(super) is_folded: bool,
    /// Дойдёт ли до него щелчок: оно не уехало за край прокрутки и его не закрывает другое окошко.
    pub(super) is_reachable: bool,
    /// Поверх стоит вопрос, на который ждут ответа: до него под ним ничего не нажать.
    pub(super) is_waiting: bool,
    node: (NodeId, TreeId),
    /// В каком слое нарисовано: в самой панели или в открытом меню.
    layer: Option<LayerId>,
}

/// По чему узнают управление в другом кадре. Место не в счёт: строки двигаются.
pub(super) type Key = (String, String, Option<LayerId>);

impl Control {
    /// Управление, которого на экране нет: им проверяют сами правила.
    pub(super) fn imagined(deeds: &[&str], about: &[&[&str]]) -> Self {
        let words = |own: &[&str]| own.iter().map(|word| (*word).to_owned()).collect();
        Self {
            role: Role::Button,
            label: String::new(),
            deeds: words(deeds),
            about: about.iter().map(|circle| words(circle)).collect(),
            panel: None,
            place: Rect::ZERO,
            is_enabled: true,
            is_folded: false,
            is_reachable: true,
            is_waiting: false,
            node: (NodeId(0), TreeId::ROOT),
            layer: None,
        }
    }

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

    /// Оно же в другом кадре. Имена в счёт идут: строка списка бывает подписана так же, как раздел над ней.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        self.key() == other.key() && self.deeds == other.deeds
    }

    /// То же управление, может быть, о другом: одна и та же кнопка у двух дорожек.
    pub(super) fn is_like(&self, other: &Self) -> bool {
        self.role == other.role && self.deeds == other.deeds && self.plain() == other.plain()
    }

    /// Подпись самой ручки: «Opacity» у ползунка, у поля «Opacity: 50%» и у кнопки «Reset Opacity».
    pub(super) fn knob(&self) -> &str {
        let knob = self.label.split(": ").next().unwrap_or_default();
        knob.strip_prefix("Reset ").unwrap_or(knob)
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

pub(super) static SPENT: [(std::sync::atomic::AtomicU64, std::sync::atomic::AtomicU64); 6] = [const {
    (
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
    )
}; 6];
pub(super) struct Timer(pub(super) usize, pub(super) std::time::Instant);
impl Drop for Timer {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::Relaxed;
        SPENT[self.0].0.fetch_add(1, Relaxed);
        SPENT[self.0]
            .1
            .fetch_add(self.1.elapsed().as_micros() as u64, Relaxed);
    }
}
pub(super) fn timer(what: usize) -> Timer {
    Timer(what, std::time::Instant::now())
}

/// Управления в порядке дерева.
pub(super) fn controls(window: &Window) -> Vec<Control> {
    let _spent = timer(0);
    let mut found = Vec::new();
    gather(window.harness.root(), &mut found);
    let context = &window.harness.ctx;
    let drawn = drawn(context);
    for own in &mut found {
        let middle = own.middle();
        let seen = drawn.get(&own.node.0.0);
        own.layer = seen.map(|(layer, _)| *layer);
        let is_allowed = |layer| context.memory(|memory| memory.allows_interaction(layer));
        own.is_waiting = own.layer.is_some_and(|layer| !is_allowed(layer));
        let is_on_top = |layer| context.layer_id_at(middle) == Some(layer);
        // За краем прокрутки управление посчитано, но не показано: щелчок туда не дойдёт.
        let is_shown = seen.is_some_and(|(_, shown)| shown.contains(middle));
        own.is_reachable = is_shown && !own.is_waiting && own.layer.is_some_and(is_on_top);
    }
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

/// В каком слое нарисовано каждое управление и какая его часть видна.
fn drawn(context: &Context) -> BTreeMap<u64, (LayerId, Rect)> {
    context.viewport(|seen| {
        let layers = seen.prev_pass.widgets.layers();
        let owned = layers.flat_map(|(layer, own)| {
            let shown = own.iter().map(|one| (one.id.value(), one.interact_rect));
            shown.map(|(id, shown)| (id, (*layer, shown)))
        });
        owned.collect()
    })
}

fn gather(node: Node<'_>, found: &mut Vec<Control>) {
    let own = node.accesskit_node();
    let author = own.author_id().unwrap_or_default();
    let deeds = deed::named(author);
    // Полотно таймлайна и кадра вида не называет, но дело у него есть.
    let is_control = !is_quiet(own.role()) || !deeds.is_empty();
    // Без места на экране остаётся то, что в этом кадре только измерили.
    if is_control && own.bounding_box().is_some() {
        found.push(Control {
            role: own.role(),
            label: own.label().unwrap_or_default(),
            deeds,
            about: deed::circles(author),
            panel: deed::panel(author).map(str::to_owned),
            place: node.rect(),
            is_enabled: !own.is_disabled(),
            is_folded: own.data().is_expanded() == Some(false),
            is_reachable: false,
            is_waiting: false,
            node: own.locate(),
            layer: None,
        });
    }
    for child in node.children() {
        gather(child, found);
    }
}

/// Прокручивает к управлению то, внутри чего оно лежит: так же его ищет рука.
pub(super) fn bring(window: &mut Window, control: &Control) {
    let (target_node, target_tree) = control.node;
    let scroll = ActionRequest {
        action: Action::ScrollIntoView,
        target_node,
        target_tree,
        data: None,
    };
    window.harness.event(Event::AccessKitActionRequest(scroll));
    window.settle();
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
