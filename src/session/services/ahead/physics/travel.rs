//! `physics.move`: проект сохранили под другим именем, и физика, лежавшая рядом с прежним файлом, едет за ним.
//!
//! За дело служба берётся сама: о переезде рассказывает тот, кто сохранил проект ([`KnownPhysics::has_moved`]). Прежнее остаётся на месте: там по-прежнему лежит прежний проект.
//!
//! [`KnownPhysics::has_moved`]: super::known::KnownPhysics::has_moved
use super::{
    HAND,
    keep::{RIGHTS, beside, entered, put},
    known::{Start, Trip},
    place::Hold,
};
use crate::{
    engine::solids::{Copied, KeptShelf, Luggage, There},
    model::{knowledge::Knowledge, project::Project},
    session::{
        services::ahead::measure::beside_projects,
        works::{
            craft::{About, Asking, Craft, Described, Inputs, Made, Ordered, SignsOfLife, Wanted},
            drafts::{Place as Spot, not_written},
            standing::Situation,
            tools::Memory,
            underway::{Underway, left},
        },
    },
};
use kernel::reasons;
use protocol::{ActsOn, HistoryEffect, Priority, Refusal, RefusalCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::io;

pub const MOVE: &str = "physics.move";

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveInput {}

pub enum MoveErrand {
    /// Переезд, который заметили сами.
    Own(Trip),
    /// Попросили довезти всё, что ещё не доехало.
    Asked,
}

pub(super) struct Travel;

impl Craft for Travel {
    type Input = MoveInput;
    type Errand = MoveErrand;

    fn described(&self) -> Described {
        Described {
            id: MOVE,
            summary: "Копирует физику, сохранённую рядом с прежним файлом проекта, к новому: проект сохранили под другим именем. Начинается это само; просят об этом, если в прошлый раз \
                      не вышло или проект закрыли раньше. Прежнее место остаётся целым, а лежащего на новом не заменяет.",
            doing: "Bringing the kept physics along",
            occupation: HAND,
            signs: SignsOfLife::Given,
            // Начатое довозят, даже если тем временем открыли другой проект: в новом файле физику уже ждут.
            about: About::Beside,
            rights: RIGHTS,
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                reasons::RESULT_NOT_STORED,
                reasons::PHYSICS_NOT_BROUGHT,
                reasons::PROJECT_NOT_NAMED,
                reasons::PHYSICS_FOLDER_BUSY,
                reasons::FILE_OPEN_ELSEWHERE,
                reasons::FILE_NOT_READ,
            ],
        }
    }

    fn order(&self, _: MoveInput, _: &Asking<'_>) -> Result<Ordered<MoveErrand>, Refusal> {
        Ok(beside_projects(MoveErrand::Asked, Priority::Interactive))
    }

    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, MoveErrand>> {
        let trips = now.memory.ahead.physics.trips().into_iter();
        let trips = trips.filter(|trip| trip.start == Start::ByItself);
        let wanted = trips.map(|trip| {
            let key = trip.number.to_string();
            Wanted::new(key, || {
                beside_projects(MoveErrand::Own(trip), Priority::Background)
            })
        });
        wanted.collect()
    }

    /// Физика осталась у прежнего файла проекта. Это видно и так, и человеку предлагают перенести её по просьбе.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &MoveErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("копируют файлы, каковы они есть: монтаж здесь ни при чём")
    }

    fn make(&self, errand: &MoveErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let ahead = &underway.tools().ahead;
        let known = &ahead.known.physics;
        // Пока ждали очереди, проект мог переехать ещё раз: везут туда, где он теперь.
        let trips = known.trips().into_iter();
        let trips: Vec<Trip> = match errand {
            MoveErrand::Own(own) => trips.filter(|trip| trip.number == own.number).collect(),
            MoveErrand::Asked => trips.collect(),
        };
        let brought = bring_all(&trips, underway)?;
        // Не довезли — тоже ответ: пока прежнего места нет, физику можно закрепить и здесь.
        known.kept.look_at_disk();
        let copied = json!(brought.copied);
        let outcome = match brought.lost {
            None => Ok(Map::from_iter([("copied".to_owned(), copied)])),
            Some(refusal) => Err(refusal.with("copied", copied)),
        };
        if !trips.is_empty() {
            known.ended(None, &outcome);
        }
        outcome.map(Made::told)
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
}

/// Что вышло из всех переездов.
#[derive(Default)]
struct Brought {
    /// Сколько файлов приехало.
    copied: usize,
    /// Почему довезли не всё. Беда первого, с кем не вышло.
    lost: Option<Refusal>,
}

/// Одного места может не быть и насовсем: папку удалили, диск выбросили. Остальным оно не помеха. Отказ — велели остановиться.
fn bring_all(trips: &[Trip], underway: &Underway<'_>) -> Result<Brought, Refusal> {
    let ahead = &underway.tools().ahead;
    let mut all = Brought::default();
    for trip in trips {
        match bring(trip, underway) {
            Ok(Some(copied)) => {
                all.copied += copied;
                ahead.known.physics.has_arrived(trip);
                ahead.place.has_arrived(&trip.from);
            }
            // Проект уехал дальше, и о недовезённом уже знают под другим номером.
            Ok(None) => {}
            Err(refusal) if underway.should_stop() => return Err(refusal),
            Err(refusal) => {
                all.lost.get_or_insert(refusal);
            }
        }
    }
    Ok(all)
}

/// Привозит всё, чего на новом месте ещё нет. Ответ — сколько файлов приехало, а `None` — проект тем временем уехал дальше. Прежнее место не трогают: там по-прежнему лежит прежний проект.
fn bring(trip: &Trip, underway: &Underway<'_>) -> Result<Option<usize>, Refusal> {
    let not_read = |error: std::io::Error| {
        eprintln!("Физика рядом с прежним файлом не прочиталась: {error}");
        let refusal = Refusal::new(RefusalCode::Failed).because(reasons::PHYSICS_NOT_BROUGHT);
        let refusal = refusal.with("why", error.kind().to_string());
        // Ни папки, ни проекта рядом с ней: человеку это говорят иначе, чем о сбое чтения.
        refusal.with("is_absent", error.kind() == io::ErrorKind::NotFound)
    };
    let luggage = Luggage::of_project(&trip.project, &trip.to).map_err(not_read)?;
    if luggage.pieces().is_empty() {
        return Ok(Some(0));
    }
    // Папка наша, только пока проект живёт рядом с ней.
    let holds = || -> Result<Option<(KeptShelf, Hold)>, Refusal> {
        let own = beside(underway)?;
        Ok(Some(own).filter(|(_, held)| held.folder == trip.to))
    };
    let Some((shelf, _)) = holds()? else {
        return Ok(None);
    };
    let all = luggage.bytes().max(1) as f32;
    let (mut done, mut copied) = (0, 0);
    for piece in luggage.pieces() {
        let mut did = |bytes: u64| {
            done += bytes;
            underway.report_in_loop(done as f32 / all);
        };
        // Приехавшим файл называют, только когда прочли его до конца: описание и длина бывают целы и у испорченного.
        let there = shelf.looks_through(&piece.target, &|| underway.should_stop());
        match there.map_err(|error| not_written(&piece.target, &error))? {
            There::Whole => {
                did(piece.bytes());
                continue;
            }
            There::Stopped => return Err(left()),
            There::Nothing | There::Spoiled => {}
        }
        let (place, draft) = {
            // Папку заводят и занимают черновиком под замком: сосед, уходя, пустую убирает.
            let Some(_held) = holds()? else {
                return Ok(None);
            };
            let place = entered(underway, &piece.target)?;
            let room = luggage.make_room();
            room.map_err(|error| not_written(&trip.to, &error))?;
            let draft = underway.draft(Spot::Exactly(place.clone()))?;
            (place, draft)
        };
        let written = piece.copy_into(draft.path(), &|| underway.should_stop(), &mut did);
        let copied_it = written.map_err(|error| match error.kind() {
            io::ErrorKind::Interrupted => left(),
            _ => not_written(&piece.target, &error),
        })?;
        if copied_it == Copied::SpoiledBefore {
            eprintln!("{} испорчен и на прежнем месте", piece.target.display());
            continue;
        }
        let ready = draft.seal()?;
        let Some((shelf, _held)) = holds()? else {
            return Ok(None);
        };
        if entered(underway, &piece.target)? != place {
            return Ok(None);
        }
        match put(ready, (&shelf, &piece.target), &place, underway) {
            Ok(()) => copied += 1,
            // Его только что положил сюда кто-то ещё.
            Err(refusal) if refusal.reason.as_deref() == Some(reasons::PLACE_TAKEN) => {}
            Err(refusal) => return Err(refusal),
        }
    }
    // Всё оказалось испорчено, и класть было нечего.
    if copied == 0
        && let Some((shelf, _held)) = holds()?
    {
        shelf.forget_empty_place();
    }
    Ok(Some(copied))
}
