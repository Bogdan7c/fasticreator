//! Суд после каждого шага. Три правила:
//! 1. программе нельзя больше, чем показывает её карточка;
//! 2. шаг не открывает того, о чём в нём не сказано;
//! 3. выбранная ступень и надетая роль заменяют прежнее: после них открыто только названное ими.

use super::{
    super::*,
    Folder,
    page::{Choice, Shown},
    steps::{Step, Term},
};
use crate::session::door::{DoorView, needs_folders};
use std::collections::BTreeMap;

/// Насколько открыто: 0 — нет, 1 — спросят, 2 — можно.
pub(super) type Rank = u8;

/// Где спрашивают о праве: `None` — право не о файлах.
pub(super) type Place = Option<Folder>;

/// Что открыто программе, по словам ядра.
pub(super) type Open = Vec<(Right, Place, Rank)>;

pub(super) fn rank(decision: Decision) -> Rank {
    match decision {
        Decision::Deny => 0,
        Decision::Ask => 1,
        Decision::Allow => 2,
    }
}

/// Права, которых не называет ни ступень, ни переключатели.
fn is_beyond_the_steps(right: Right) -> bool {
    matches!(
        right,
        Right::ReadSources
            | Right::ReadDeep
            | Right::Engineering
            | Right::Microphone
            | Right::RunPrograms
    )
}

fn places(right: Right) -> Vec<Place> {
    if needs_folders(right) {
        Folder::ALL.into_iter().map(Some).collect()
    } else {
        vec![None]
    }
}

/// Решение ядра по каждому праву и каждой папке.
pub(super) fn open_to(view: &DoorView, program: &str, folders: &[String; 2]) -> Open {
    let mut open = Vec::new();
    let known = view
        .connectors
        .iter()
        .find(|one| one.connector.name == program);
    let Some(known) = known else {
        return open;
    };
    for ruling in &known.rulings {
        for place in places(ruling.right) {
            let rank_here = match place {
                None => rank(ruling.decision),
                Some(folder) => {
                    let path = Path::new(&folders[folder as usize]);
                    let rows: Vec<Rank> = ruling
                        .grants
                        .iter()
                        .filter(|grant| {
                            let folders = &grant.scope.folders;
                            folders.is_empty() || folders.iter().any(|own| path.starts_with(own))
                        })
                        .map(|grant| rank(grant.decision))
                        .collect();
                    // Запрет в этом месте сильнее разрешения.
                    match rows.contains(&0) {
                        true => 0,
                        false => rows.into_iter().max().unwrap_or(0),
                    }
                }
            };
            open.push((ruling.right, place, rank_here));
        }
    }
    open
}

fn at(open: &Open, right: Right, place: Place) -> Rank {
    let found = open
        .iter()
        .find(|(one, other, _)| *one == right && *other == place);
    found.map_or(0, |(_, _, rank)| *rank)
}

/// Что говорит о праве надетая роль: её карточку человек может открыть и прочесть.
pub(super) fn role_says(view: &DoorView, role: Option<&str>, right: Right) -> Rank {
    let worn = view
        .roles
        .iter()
        .find(|one| Some(one.role.name.as_str()) == role);
    let grants = worn
        .map(|one| one.role.grants.as_slice())
        .unwrap_or_default();
    let own = grants.iter().filter(|grant| grant.right == right);
    own.map(|grant| rank(grant.decision)).max().unwrap_or(0)
}

/// Слова под переключателем, после которых права нет, что бы ни стояло на сегментах.
const REFUSALS: [&str; 4] = [
    words::TIME_IS_OVER,
    words::NO_FOLDER_YET,
    words::FOLDER_UNREADABLE,
    words::BYTES_SPENT,
];

/// Больше этого программе по странице нельзя.
fn shown_most(page: &Shown, right: Right, place: Place) -> Rank {
    if page.folders_hide(place) {
        return 0;
    }
    let row = page.row(right);
    let mut most = match row.chosen {
        Some(Choice::No) => 0,
        Some(Choice::Ask) => 1,
        Some(Choice::Yes) => 2,
        // «Role» сам ничего не говорит: ответ — в строке под ним.
        Some(Choice::Role) => {
            if row.says("Allowed by role") {
                2
            } else if row.says("asks you each time") || row.says("asked each time") {
                1
            } else {
                0
            }
        }
        // Разные ответы в разных местах: общей черты страница не проводит.
        None => 2,
    };
    if REFUSALS.iter().any(|why| row.says(why)) {
        most = 0;
    }
    if let Some((_, is_on)) = page.switches.iter().find(|(knob, _)| knob.right() == right) {
        most = most.min(if *is_on { 2 } else { 0 });
    }
    if right == Right::Export
        && let Some(export) = page.export
    {
        most = most.min(rank(export));
    }
    // Отмеченная ступень сама говорит, что она даёт; сверх неё — только то, что на карточке названо отдельно.
    let is_named_apart = right == Right::Export
        || is_beyond_the_steps(right)
        || page.switches.keys().any(|knob| knob.right() == right);
    if let Some(level) = page.level
        && !is_named_apart
    {
        most = most.min(step_gives(level, right));
    }
    most
}

impl Shown {
    fn folders_hide(&self, place: Place) -> bool {
        place.is_some_and(|folder| !self.folders.contains(&folder))
    }
}

/// Что даёт ступень с этим правом. Файлы — в папках, что на карточке.
fn step_gives(level: Level, right: Right) -> Rank {
    if needs_folders(right) {
        return if level > Level::NoAccess { 2 } else { 0 };
    }
    let grants = Access::usual(level).grants();
    let own = grants.iter().filter(|grant| grant.right == right);
    own.map(|grant| rank(grant.decision)).max().unwrap_or(0)
}

/// Память о том, что выключила уборка последней папки: новая папка это возвращает, и так обещано договором.
pub(super) type Lost = BTreeMap<String, Rank>;

/// Всё, что нужно для суда об одном шаге.
pub(super) struct Deed<'a> {
    pub step: Step,
    /// Карточка, на которую человек смотрел, когда действовал.
    pub before: &'a Shown,
    pub view: &'a DoorView,
    /// Имя роли, которую программа носила до шага.
    pub role_before: Option<String>,
    /// Имя роли, о которой шаг: надеваемой или правленой.
    pub role_meant: Option<String>,
    pub lost: &'a Lost,
}

impl Deed<'_> {
    /// До этого шаг вправе открыть это право в этом месте. `program_is_focus` — о ней ли действие.
    fn says(&self, right: Right, place: Place, program_is_focus: bool) -> Rank {
        let listed = !self.before.folders_hide(place);
        let row_offers = |right: Right| match self.before.row(right).chosen {
            Some(Choice::Yes) => 2,
            Some(Choice::Ask) => 1,
            Some(Choice::Role) => role_says(self.view, self.role_before.as_deref(), right),
            _ => 0,
        };
        // Правка роли касается всех, кто её носит; всё прочее — только программы на раскрытой карточке.
        if let Step::RoleAnswer(_, meant, choice) = self.step {
            let says = match choice {
                Choice::No => 0,
                Choice::Ask => 1,
                _ => 2,
            };
            return if meant == right { says } else { 0 };
        }
        if !program_is_focus {
            return 0;
        }
        match self.step {
            Step::Level(level) => {
                if listed {
                    step_gives(level, right)
                } else {
                    0
                }
            }
            Step::Answer(meant, choice) if meant == right && listed => match choice {
                Choice::No => 0,
                Choice::Ask => 1,
                Choice::Yes => 2,
                Choice::Role => role_says(self.view, self.role_before.as_deref(), right),
            },
            Step::Switch(knob) => {
                let is_meant = knob.right() == right
                    || (knob.right() == Right::ChangeSettings && right == Right::ReadSettings);
                let is_turned_on = self.before.switches.get(&knob) == Some(&false);
                if is_meant && is_turned_on { 2 } else { 0 }
            }
            Step::Export(decision) if right == Right::Export => rank(decision),
            Step::Works(Term::Forever | Term::Hour | Term::Day | Term::Week) => {
                // Новый срок возвращает только то, что закрыл вышедший.
                let is_expired = self
                    .before
                    .rows
                    .values()
                    .any(|row| row.says(words::TIME_IS_OVER));
                if is_expired && listed {
                    row_offers(right)
                } else {
                    0
                }
            }
            Step::AddFolder(folder) if place == Some(folder) => {
                let lost = self.lost.get(words::title(right)).copied();
                match lost {
                    // Запомненный при уборке последней папки ответ сильнее ступени: карточка читается ею лишь потому, что строк о файлах не осталось.
                    Some(lost) => row_offers(right).max(lost),
                    // У ступени строка «Files» сама говорит: читать и писать. Без ступени папку получают только включённые права.
                    None if self.before.is_step_card() => 2,
                    None => row_offers(right),
                }
            }
            Step::Wear(_) if listed => role_says(self.view, self.role_meant.as_deref(), right),
            _ => 0,
        }
    }

    /// Заменяет ли шаг всё прежнее: тогда названное — потолок и для того, что уже было открыто.
    fn replaces(&self) -> bool {
        match self.step {
            Step::Level(level) => self.before.level != Some(level),
            Step::Wear(_) => self.role_meant != self.role_before,
            _ => false,
        }
    }
}

/// Что не так после шага: род беды (по нему одинаковые беды не повторяют) и подробности.
#[derive(Debug, Clone)]
pub(super) struct Finding {
    pub kind: String,
    pub told: String,
}

fn place_name(place: Place) -> String {
    place.map_or_else(String::new, |folder| format!(" в папке {folder:?}"))
}

/// Правило 1: ядро не даёт больше, чем видно на карточке.
pub(super) fn beyond_the_page(page: &Shown, open: &Open, step: Step) -> Option<Finding> {
    if page.is_off {
        return None;
    }
    for (right, place, may) in open {
        let most = shown_most(page, *right, *place);
        if *may > most {
            return Some(Finding {
                kind: format!(
                    "больше показанного: {}",
                    if needs_folders(*right) {
                        "файлы"
                    } else {
                        "права"
                    }
                ),
                told: format!(
                    "после {step:?} по {right:?}{} ядро даёт {may}, а карточка показывает {most}: {:?}; \
                     ступень {:?}, папки {:?}",
                    place_name(*place),
                    page.row(*right),
                    page.level,
                    page.folders,
                ),
            });
        }
    }
    None
}

/// Правила 2 и 3: что открылось или осталось открытым сверх сказанного шагом.
pub(super) fn unsaid(
    deed: &Deed<'_>,
    (before, after): (&Open, &Open),
    program_is_focus: bool,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    // Файл, поправленный руками, — не действие на странице: он вправе сказать что угодно.
    if matches!(deed.step, Step::ByHand(_)) {
        return findings;
    }
    let replaces = program_is_focus && deed.replaces();
    for (right, place, may) in after {
        let had = at(before, *right, *place);
        let said = deed.says(*right, *place, program_is_focus);
        let is_new = *may > had && *may > said;
        let is_kept = replaces && *may > said;
        if is_new || is_kept {
            let how = if is_new {
                "открыл"
            } else {
                "оставил открытым"
            };
            let what = if needs_folders(*right) {
                "файлы"
            } else {
                "права"
            };
            findings.push(Finding {
                kind: format!("шаг {how} несказанное: {} — {what}", name_of(deed.step)),
                told: format!(
                    "{:?} {how} {right:?}{}: было {had}, стало {may}, а шаг говорит о {said}",
                    deed.step,
                    place_name(*place),
                ),
            });
        }
    }
    findings
}

/// Род шага без его подробностей.
fn name_of(step: Step) -> String {
    let written = format!("{step:?}");
    let end = written.find('(').unwrap_or(written.len());
    written[..end].to_owned()
}
