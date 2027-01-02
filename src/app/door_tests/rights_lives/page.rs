//! Страница Connections, прочитанная как человеком: подписи и положения переключателей, а не поля программы.

use super::{super::*, Folder};
use egui::accesskit::{Role, Toggled};
use egui_kittest::{Node, kittest::NodeT as _};
use std::collections::{BTreeMap, BTreeSet};

/// Переключатели первого уровня карточки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Knob {
    SeeSettings,
    ChangeSettings,
    Shelves,
    OwnEffects,
    Models,
}

impl Knob {
    pub(super) const ALL: [Self; 5] = [
        Self::SeeSettings,
        Self::ChangeSettings,
        Self::Shelves,
        Self::OwnEffects,
        Self::Models,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::SeeSettings => words::SEE_SETTINGS,
            Self::ChangeSettings => words::CHANGE_SETTINGS,
            Self::Shelves => words::CHANGE_SHELVES,
            Self::OwnEffects => words::OWN_EFFECTS,
            Self::Models => words::DOWNLOAD_MODELS,
        }
    }

    pub(super) fn right(self) -> Right {
        match self {
            Self::SeeSettings => Right::ReadSettings,
            Self::ChangeSettings => Right::ChangeSettings,
            Self::Shelves => Right::ChangeShelves,
            Self::OwnEffects => Right::CompileShaders,
            Self::Models => Right::Network,
        }
    }
}

/// Положение сегментов в строке права.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    No,
    Ask,
    Yes,
    Role,
}

impl Choice {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::No => "No",
            Self::Ask => "Ask",
            Self::Yes => "Yes",
            Self::Role => "Role",
        }
    }
}

/// Строка права в полном списке.
#[derive(Debug, Clone, Default)]
pub(super) struct Row {
    /// `None` — ни один сегмент не отмечен: ответы разные.
    pub chosen: Option<Choice>,
    /// Всё, что сказано под переключателем.
    pub told: Vec<String>,
}

impl Row {
    pub(super) fn says(&self, words: &str) -> bool {
        self.told.iter().any(|told| told.contains(words))
    }
}

/// Что видно на раскрытой карточке программы.
#[derive(Debug, Clone, Default)]
pub(super) struct Shown {
    /// На карточке «Turn on»: программа выключена.
    pub is_off: bool,
    /// Есть ли переключатель ступеней и какая отмечена.
    pub has_steps: bool,
    pub level: Option<Level>,
    /// На карточке «Take off the role».
    pub is_worn: bool,
    pub export: Option<Decision>,
    pub switches: BTreeMap<Knob, bool>,
    /// Папки, названные в строке «Files».
    pub folders: BTreeSet<Folder>,
    pub rows: BTreeMap<u8, Row>,
}

impl Shown {
    pub(super) fn row(&self, right: Right) -> Row {
        self.rows.get(&key(right)).cloned().unwrap_or_default()
    }

    /// Ступень с подробностями на виду: у «No access» и роли переключателей нет.
    pub(super) fn is_step_card(&self) -> bool {
        !self.is_worn && self.level.is_some_and(|level| level > Level::NoAccess)
    }
}

/// `Right` без порядка: для словаря берут его место в списке всех прав.
fn key(right: Right) -> u8 {
    let place = Right::ALL.iter().position(|one| *one == right);
    place.expect("право из списка") as u8
}

pub(super) fn label_of(node: &Node<'_>) -> String {
    let node = node.accesskit_node();
    node.label().or_else(|| node.value()).unwrap_or_default()
}

pub(super) fn role_of(node: &Node<'_>) -> Role {
    node.accesskit_node().role()
}

pub(super) fn is_on(node: &Node<'_>) -> Option<bool> {
    node.accesskit_node()
        .toggled()
        .map(|toggled| toggled == Toggled::True)
}

/// Право, в чьей строке стоит узел.
fn row_of(node: &Node<'_>) -> Option<Right> {
    let mut above = node.parent();
    while let Some(parent) = above {
        if role_of(&parent) == Role::Group {
            let name = label_of(&parent);
            let mut rights = Right::ALL.iter().copied();
            if let Some(right) = rights.find(|right| words::title(*right) == name) {
                return Some(right);
            }
        }
        above = parent.parent();
    }
    None
}

/// Все узлы окна.
pub(super) fn nodes<'window>(window: &'window Window) -> Vec<Node<'window>> {
    let root = window.harness.root();
    root.children_recursive().collect()
}

/// Стоят ли два узла на одной строке экрана.
pub(super) fn same_line(one: &Node<'_>, other: &Node<'_>) -> bool {
    (one.rect().center().y - other.rect().center().y).abs() < 12.0
}

/// Кнопка на строке с этой подписью: так человек узнаёт, чья она.
pub(super) fn beside<'window>(
    window: &'window Window,
    words_of_line: &str,
    button: &str,
) -> Option<Node<'window>> {
    let all = nodes(window);
    let line = *all
        .iter()
        .find(|node| role_of(node) == Role::Label && label_of(node) == words_of_line)?;
    all.into_iter().find(|node| {
        role_of(node) == Role::Button && label_of(node) == button && same_line(node, &line)
    })
}

/// Читает раскрытую карточку программы `program`.
pub(super) fn read(window: &Window, program: &str, folders: &[String; 2]) -> Shown {
    let mut shown = Shown {
        is_off: beside(window, program, "Turn on").is_some(),
        ..Shown::default()
    };
    let all = nodes(window);
    let export_line = all
        .iter()
        .find(|node| label_of(node) == "Ask me" && is_on(node).is_some())
        .copied();
    for node in &all {
        let name = label_of(node);
        if let Some(right) = row_of(node) {
            let row = shown.rows.entry(key(right)).or_default();
            if role_of(node) == Role::Label {
                row.told.push(name);
            } else if is_on(node) == Some(true) {
                let choices = [Choice::No, Choice::Ask, Choice::Yes, Choice::Role];
                let chosen = choices.into_iter().find(|choice| choice.label() == name);
                row.chosen = chosen.or(row.chosen);
            }
            continue;
        }
        match role_of(node) {
            Role::Label => {
                for folder in Folder::ALL {
                    // Рядом с путём в той же подписи может стоять пометка («off»): папка всё равно на карточке.
                    if name.starts_with(&folders[folder as usize]) {
                        shown.folders.insert(folder);
                    }
                }
            }
            Role::CheckBox => {
                let knob = Knob::ALL.into_iter().find(|knob| knob.label() == name);
                if let Some((knob, on)) = knob.zip(is_on(node)) {
                    shown.switches.insert(knob, on);
                }
            }
            Role::Button => {
                shown.is_worn |= name == words::TAKE_OFF_ROLE;
                let Some(on) = is_on(node) else {
                    continue;
                };
                if let Some(level) = Level::ALL.into_iter().find(|level| level.title() == name) {
                    shown.has_steps = true;
                    if on {
                        shown.level = Some(level);
                    }
                }
                let is_export = export_line
                    .as_ref()
                    .is_some_and(|line| same_line(node, line));
                if is_export && on {
                    shown.export = match name.as_str() {
                        "No" => Some(Decision::Deny),
                        "Ask me" => Some(Decision::Ask),
                        "Yes" => Some(Decision::Allow),
                        _ => None,
                    };
                }
            }
            _ => {}
        }
    }
    shown
}
