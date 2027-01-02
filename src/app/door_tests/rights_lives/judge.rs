//! Суд после каждого шага: программе нельзя больше, чем показывает её карточка. Что правка меняет только названное ею, смотрит
//! проверка закона у самих правок (`src/session/door/law_tests.rs`): её ожидание не повторяет кода карточки.

use super::{
    super::*,
    Folder,
    page::{Choice, Shown},
    steps::Step,
};
use crate::session::door::{DoorView, needs_folders};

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

/// Что не так после шага: род беды (по нему одинаковые беды не повторяют) и подробности.
#[derive(Debug, Clone)]
pub(super) struct Finding {
    pub kind: String,
    pub told: String,
}

fn place_name(place: Place) -> String {
    place.map_or_else(String::new, |folder| format!(" в папке {folder:?}"))
}

/// Ядро не даёт больше, чем видно на карточке.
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
