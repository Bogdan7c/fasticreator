//! Можно ли это сделать прямо сейчас.
//!
//! Второго набора правил здесь нет: операцию выполняют над копией проекта и смотрят, чем кончилось. Вход берут из её
//! примера, а номера, моменты и ручки в нём — от того, к чему она относится.
use super::{LANGUAGE, schemas::Step};
use crate::{
    blame::references,
    fault::Fault,
    package::{Stage, perform},
    reads::{self, KnobView},
    reasons,
    wire::time::{text_of, ticks_of},
};
use document::model::{
    ids::ClipId,
    project::{Clip, ClipContent, Project},
    time::Time,
};
use protocol::{Availability, Command, ObjectId, RefusalCode};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// К чему относится операция: что выбрано, самое важное первым, и где стоит указатель времени.
#[derive(Clone, Debug, Default)]
pub struct Aim {
    pub objects: Vec<ObjectId>,
    pub at: Time,
}

impl Aim {
    /// Выбранное и момент, как их называет клиент. Момент не назван — начало монтажа.
    pub fn read(objects: &[ObjectId], at: Option<&str>) -> Result<Self, Fault> {
        let ticks = at.map_or(Ok(0), ticks_of);
        let at = ticks.map(Time::from_ticks);
        Ok(Self {
            objects: objects.to_vec(),
            at: at.map_err(|fault| fault.inside("at"))?,
        })
    }
}

/// Проба: что именно выполнили над копией и что вышло.
#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    pub command: Command,
    pub availability: Availability,
}

/// Выйдет ли этот пакет сейчас. Проект остаётся прежним.
pub fn availability(stage: Stage<'_>, commands: &[Command]) -> Availability {
    match perform(stage, commands) {
        Ok(_) => Availability::Ready,
        Err(refusal) => Availability::Refused(refusal),
    }
}

/// Пробует операцию на том, к чему она относится. `None` — такой операции в языке нет.
///
/// Если выбранного не хватает — операция хочет два клипа, а выбран один, — отказ `target.missing` называет вид
/// недостающего. Ответ годится для кнопки и списка действий; свой точный вход клиент проверяет через [`availability`].
pub fn probe(stage: Stage<'_>, operation: &str, aim: &Aim) -> Option<Probe> {
    let command = LANGUAGE.commands.get(operation)?;
    let mut input = (command.description.example)();
    let project = stage.snapshot.seen_from(stage.place, stage.knowledge());
    let filled = match project {
        Ok(project) => Hand::reaching(&project, aim).fill(&command.input, &mut input),
        // О пропавшем месте расскажет сам прогон.
        Err(_) => Ok(()),
    };
    let command = Command {
        op: operation.to_owned(),
        input,
        created_as: None,
    };
    let availability = match filled {
        Ok(()) => availability(stage, std::slice::from_ref(&command)),
        Err(missing) => Availability::Refused(missing.into()),
    };
    Some(Probe {
        command,
        availability,
    })
}

/// Чем заполняют пример: объекты вокруг выбранного и время.
struct Hand<'a> {
    /// Выбранное, а за ним то, что с ним связано: дорожка клипа, его эффекты, маски, файл.
    objects: Vec<ObjectId>,
    at: Time,
    clip: Option<&'a Clip>,
}

impl<'a> Hand<'a> {
    fn reaching(project: &'a Project, aim: &Aim) -> Self {
        let mut objects = aim.objects.clone();
        // Связанное видно по чтению объекта. Два шага доводят от клипа через графику до её видов.
        for _ in 0..2 {
            for object in objects.clone() {
                let shelf = reads::object_in(project, &object).unwrap_or(Value::Null);
                for (_, related) in references(&shelf) {
                    if !objects.contains(&related) {
                        objects.push(related);
                    }
                }
            }
        }
        let clip = objects.iter().find_map(|object| match object {
            ObjectId::Clip(number) => project.clip(ClipId::from_value(*number)),
            _ => None,
        });
        Self {
            objects,
            at: aim.at,
            clip,
        }
    }

    fn fill(&self, schema: &Value, input: &mut Value) -> Result<(), Fault> {
        let shifts = Shifts::between(schema, input, self);
        let mut cast: BTreeMap<String, String> = BTreeMap::new();
        let mut missing = None;
        let knob = self.clip.and_then(|clip| self.first_knob(clip));
        let mut put = |rules: &Map<String, Value>, value: &mut Value| {
            if let Some(kind) = rules.get("x-object").and_then(Value::as_str) {
                match self.object_for(value, kind, &mut cast) {
                    Some(name) => *value = Value::String(name),
                    None => missing = missing.take().or_else(|| Some(kind.to_owned())),
                }
                return Step::Past;
            }
            if let Some(clock) = rules.get("x-clock").and_then(Value::as_str) {
                shifts.apply(clock, value);
                return Step::Past;
            }
            if rules.contains_key("x-knobs") {
                *value = json!({});
                return Step::Past;
            }
            if rules.contains_key("x-text-range") {
                if let Some(range) = self.whole_text() {
                    *value = range;
                }
                return Step::Past;
            }
            if rules.contains_key("x-knob") {
                if let Some(knob) = &knob {
                    *value = crate::printing::value_of(&knob.knob);
                }
                return Step::Past;
            }
            Step::Inside
        };
        LANGUAGE.inputs.walk(schema, input, &mut put);
        // Значение ключа обязано быть того вида, какой у подставленной ручки.
        if let (Some(knob), Some(fields)) = (&knob, input.as_object_mut())
            && fields.contains_key("knob")
            && let Some(value) = fields.get_mut("value")
        {
            *value = crate::printing::value_of(&knob.now);
        }
        match missing {
            Some(kind) => Err(
                Fault::with_code(RefusalCode::NotFound, reasons::TARGET_MISSING)
                    .with("expected", kind),
            ),
            None => Ok(()),
        }
    }

    /// Объект вместо роли из примера: одной роли — один и тот же, разным ролям — разные.
    fn object_for(
        &self,
        role: &Value,
        kind: &str,
        cast: &mut BTreeMap<String, String>,
    ) -> Option<String> {
        let role = role.as_str()?;
        if let Some(known) = cast.get(role) {
            return Some(known.clone());
        }
        let mut own = self.objects.iter().filter(|own| own.kind().word() == kind);
        let free = own.find(|own| {
            let name = own.to_string();
            cast.values().all(|taken| *taken != name)
        })?;
        cast.insert(role.to_owned(), free.to_string());
        Some(free.to_string())
    }

    fn whole_text(&self) -> Option<Value> {
        let ClipContent::Text { text } = self.clip?.content() else {
            return None;
        };
        Some(json!({ "start": 0, "end": text.len() }))
    }

    /// Первая ручка клипа, на которую ставят ключи.
    fn first_knob(&self, clip: &Clip) -> Option<KnobView> {
        let mut knobs = reads::knobs_of(clip, self.at).into_iter();
        knobs.find(|knob| knob.is_animatable)
    }
}

/// На сколько сдвинуть моменты примера, чтобы самый ранний встал на указатель времени. Сдвиг у часов один на всех:
/// отрезок остаётся отрезком. Длины, сдвиги и моменты файла пример знает сам.
struct Shifts {
    timeline: i64,
    clip: i64,
    /// Дальше конца клипа его собственных моментов не бывает.
    clip_end: i64,
}

const TIMELINE: &str = "timeline";
const CLIP: &str = "clip";

impl Shifts {
    fn between(schema: &Value, input: &Value, hand: &Hand<'_>) -> Self {
        let mut earliest: BTreeMap<String, i64> = BTreeMap::new();
        let mut look = |rules: &Map<String, Value>, value: &mut Value| {
            let Some(clock) = rules.get("x-clock").and_then(Value::as_str) else {
                return Step::Inside;
            };
            if let Some(ticks) = value.as_str().and_then(|text| ticks_of(text).ok()) {
                let first = earliest.entry(clock.to_owned()).or_insert(ticks);
                *first = ticks.min(*first);
            }
            Step::Past
        };
        LANGUAGE.inputs.walk(schema, &mut input.clone(), &mut look);
        let shift = |clock: &str, wanted: Time| {
            let first = earliest.get(clock).copied().unwrap_or(wanted.ticks());
            wanted.ticks() - first
        };
        let local = hand
            .clip
            .map_or(Time::ZERO, |clip| clip.local_time(hand.at));
        Self {
            timeline: shift(TIMELINE, hand.at),
            clip: shift(CLIP, local),
            clip_end: hand.clip.map_or(i64::MAX, |clip| clip.duration().ticks()),
        }
    }

    fn apply(&self, clock: &str, value: &mut Value) {
        let Some(ticks) = value.as_str().and_then(|text| ticks_of(text).ok()) else {
            return;
        };
        let moved = match clock {
            TIMELINE => ticks + self.timeline,
            CLIP => (ticks + self.clip).min(self.clip_end),
            _ => return,
        };
        *value = Value::String(text_of(moved));
    }
}
