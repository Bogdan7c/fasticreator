//! `physics.move`: проект сохранили под другим именем, и физика, лежавшая рядом с прежним файлом, едет за ним.
//!
//! За дело служба берётся сама: о переезде рассказывает тот, кто сохранил проект ([`KnownPhysics::has_moved`]). Прежнее остаётся на месте: там по-прежнему лежит прежний проект.
//!
//! [`KnownPhysics::has_moved`]: super::known::KnownPhysics::has_moved
use super::{HAND, keep::RIGHTS, known::Trip};
use crate::{
    engine::solids::Luggage,
    model::{knowledge::Knowledge, project::Project},
    session::{
        services::ahead::measure::beside_projects,
        works::{
            craft::{About, Asking, Craft, Described, Inputs, Made, Ordered, SignsOfLife, Wanted},
            drafts::{Place as Spot, not_written},
            standing::Situation,
            underway::{Underway, left},
        },
    },
};
use kernel::reasons;
use protocol::{ActsOn, HistoryEffect, Priority, Refusal};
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
                      не вышло. Лежащего на новом месте не заменяет.",
            doing: "Bringing the kept physics along",
            occupation: HAND,
            signs: SignsOfLife::Given,
            // Начатое довозят, даже если тем временем открыли другой проект: в новом файле физику уже ждут.
            about: About::Beside,
            rights: RIGHTS,
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[reasons::RESULT_NOT_STORED],
        }
    }

    fn order(&self, _: MoveInput, _: &Asking<'_>) -> Result<Ordered<MoveErrand>, Refusal> {
        Ok(beside_projects(MoveErrand::Asked, Priority::Interactive))
    }

    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, MoveErrand>> {
        let trips = now.memory.ahead.physics.trips().into_iter();
        let wanted = trips.map(|trip| {
            let key = trip.number.to_string();
            Wanted::new(key, || {
                beside_projects(MoveErrand::Own(trip), Priority::Background)
            })
        });
        wanted.collect()
    }

    fn inputs(&self, _: &MoveErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("копируют файлы, каковы они есть: монтаж здесь ни при чём")
    }

    fn make(&self, errand: &MoveErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let known = &underway.tools().ahead.known.physics;
        let trips = match errand {
            MoveErrand::Own(trip) => vec![trip.clone()],
            MoveErrand::Asked => known.trips(),
        };
        let mut copied = 0;
        for trip in trips {
            let brought = bring(&trip, underway);
            if !underway.should_stop() {
                known.ended(&brought);
            }
            copied += brought?;
            known.has_arrived(&trip);
        }
        known.kept.look_at_disk();
        Ok(Made::told(Map::from_iter([(
            "copied".to_owned(),
            json!(copied),
        )])))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
}

/// Привозит всё, чего на новом месте ещё нет. Ответ — сколько файлов приехало.
fn bring(trip: &Trip, underway: &Underway<'_>) -> Result<usize, Refusal> {
    let luggage = Luggage::between(&trip.from, &trip.to);
    if luggage.pieces().is_empty() {
        return Ok(0);
    }
    let room = luggage.make_room();
    room.map_err(|error| not_written(&trip.to, &error))?;
    let all = luggage.bytes().max(1) as f32;
    let (mut done, mut copied) = (0, 0);
    for piece in luggage.pieces() {
        let draft = underway.draft(Spot::Exactly(piece.target.clone()))?;
        let mut did = |bytes: u64| {
            done += bytes;
            underway.report_in_loop(done as f32 / all);
        };
        let written = piece.copy_into(draft.path(), &|| underway.should_stop(), &mut did);
        written.map_err(|error| match error.kind() {
            io::ErrorKind::Interrupted => left(),
            _ => not_written(&piece.target, &error),
        })?;
        let ready = draft.seal()?;
        match underway.publish(vec![ready]) {
            Ok(()) => copied += 1,
            // Его только что положил сюда кто-то ещё: другое окно с тем же проектом.
            Err(refusal) if refusal.reason.as_deref() == Some(reasons::PLACE_TAKEN) => {}
            Err(refusal) => return Err(refusal),
        }
    }
    Ok(copied)
}
