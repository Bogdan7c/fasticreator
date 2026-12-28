//! Имена того, чего в проекте ещё нет.
//!
//! Проба и жест создают объекты с настоящими номерами, но номера эти ничьи: снимут жест — и тот же номер получит чужой
//! объект. Поэтому наружу едет «clip:new-1», а внутрь — обратно номер, который за этим именем стоит.
use crate::{
    language::{rename_in_answer, rename_in_input},
    package::Report,
};
use document::model::project::Project;
use protocol::{Conflict, ObjectId, Place, Refusal, Sequence, Unit};
use serde_json::Value;
use std::ops::Range;

/// Номера, которых снаружи называть нельзя.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unborn(Vec<Range<u64>>);

impl Unborn {
    /// `numbers` — всё, что создала проба, по порядку.
    pub const fn numbered(numbers: Vec<Range<u64>>) -> Self {
        Self(numbers)
    }

    /// Всё, что создала проба. `trial` — её документ, которого ещё никто не подтвердил.
    pub fn in_trial(trial: &Project) -> Self {
        Self::run(trial.unconfirmed_numbers())
    }

    /// Всё, чего нет в `project`: так читают отказ пакету, который ничего не создал. Снимок берут до пробы: у живого
    /// документа свободный номер уже мог уйти дальше.
    pub fn beyond(project: &Project) -> Self {
        Self::run(project.free_number()..u64::MAX)
    }

    /// То же вместе со всем, чего в `project` ещё нет.
    #[must_use]
    pub fn and_beyond(mut self, project: &Project) -> Self {
        self.0.push(project.free_number()..u64::MAX);
        self
    }

    fn run(numbers: Range<u64>) -> Self {
        Self(Vec::from([numbers]))
    }

    /// Который это из созданных, считая с единицы.
    fn count_of(&self, number: u64) -> Option<u64> {
        let mut passed = 0;
        for run in &self.0 {
            if run.contains(&number) {
                return Some(passed + (number - run.start) + 1);
            }
            passed += run.end - run.start;
        }
        None
    }

    fn number_of(&self, count: u64) -> Option<u64> {
        let mut rest = count.checked_sub(1)?;
        for run in &self.0 {
            let length = run.end - run.start;
            if rest < length {
                return Some(run.start + rest);
            }
            rest -= length;
        }
        None
    }

    /// Имя для чужих глаз.
    #[must_use]
    pub fn name(&self, object: ObjectId) -> ObjectId {
        let (number, inside) = match &object {
            ObjectId::Project | ObjectId::Format(_) | ObjectId::New { .. } => return object,
            ObjectId::Look { compound, look } => (*compound, Some(look.as_str().to_owned())),
            ObjectId::Pin { clip, pin: part }
            | ObjectId::Zone { clip, zone: part }
            | ObjectId::Force { clip, force: part } => (*clip, Some(part.to_string())),
            own => match number_in(own) {
                Some(number) => (number, None),
                None => return object,
            },
        };
        match self.count_of(number) {
            Some(which) => ObjectId::New {
                kind: object.kind(),
                which,
                inside,
            },
            None => object,
        }
    }

    /// Настоящее имя. `None` — столько всего проба не создавала.
    pub fn real(&self, object: &ObjectId) -> Option<ObjectId> {
        let ObjectId::New {
            kind,
            which,
            inside,
        } = object
        else {
            return Some(object.clone());
        };
        let number = self.number_of(*which)?;
        let name = match inside {
            Some(inside) => format!("{}:{number}/{inside}", kind.word()),
            None => format!("{}:{number}", kind.word()),
        };
        name.parse().ok()
    }

    pub fn place(&self, place: Place) -> Place {
        let sequence = match place.sequence {
            Sequence::Compound(number) => match self.count_of(number) {
                Some(which) => Sequence::New(which),
                None => Sequence::Compound(number),
            },
            own => own,
        };
        Place { sequence, ..place }
    }

    /// Место, которое клиент назвал именем из пробы.
    pub fn real_place(&self, place: Place) -> Place {
        let sequence = match place.sequence {
            Sequence::New(which) => match self.number_of(which) {
                Some(number) => Sequence::Compound(number),
                None => Sequence::New(which),
            },
            own => own,
        };
        Place { sequence, ..place }
    }

    #[must_use]
    pub fn report(&self, report: Report) -> Report {
        let mut report = report;
        for created in &mut report.created {
            created.object = self.name(created.object.clone());
        }
        for touched in &mut report.touched {
            touched.object = self.name(touched.object.clone());
            touched.place = self.place(touched.place.clone());
        }
        for consequence in &mut report.consequences {
            let object = consequence.object.take();
            consequence.object = object.map(|object| self.name(object));
        }
        report
    }

    #[must_use]
    pub fn refusal(&self, refusal: Refusal) -> Refusal {
        let mut refusal = refusal;
        refusal.object = refusal.object.map(|object| Box::new(self.name(*object)));
        for detail in refusal.details.values_mut() {
            self.rename_strings(detail);
        }
        let conflicts = std::mem::take(&mut refusal.conflicts).into_iter();
        refusal.conflicts = conflicts.map(|conflict| self.conflict(conflict)).collect();
        refusal
    }

    fn conflict(&self, conflict: Conflict) -> Conflict {
        Conflict {
            object: self.name(conflict.object),
            place: self.place(conflict.place),
            because_of: conflict.because_of.map(|unit| Unit {
                object: self.name(unit.object),
                place: self.place(unit.place),
                ..unit
            }),
            ..conflict
        }
    }

    /// Подробности отказа схемы не имеют, но имя объекта в них — всегда строка целиком.
    fn rename_strings(&self, value: &mut Value) {
        match value {
            Value::String(text) => {
                if let Ok(object) = text.parse::<ObjectId>() {
                    *text = self.name(object).to_string();
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.rename_strings(item)),
            Value::Object(fields) => fields
                .values_mut()
                .for_each(|field| self.rename_strings(field)),
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }

    /// Имена в ответе чтения. Где в нём имена, говорит схема: клип, который человек назвал «clip:12», ими не станет.
    pub fn answer(&self, query: &str, items: &mut Value) {
        if self.0.iter().all(Range::is_empty) {
            return;
        }
        rename_in_answer(query, items, &mut |object| self.name(object));
    }

    /// Имена во входе чтения, которым смотрят на пробу.
    pub fn input(&self, query: &str, input: &mut Value) {
        rename_in_input(query, input, &mut |object| {
            self.real(&object).unwrap_or(object)
        });
    }
}

fn number_in(object: &ObjectId) -> Option<u64> {
    match object {
        ObjectId::Media(number)
        | ObjectId::Track(number)
        | ObjectId::Clip(number)
        | ObjectId::Effect(number)
        | ObjectId::EffectFolder(number)
        | ObjectId::SharedEffect(number)
        | ObjectId::Mask(number)
        | ObjectId::Motion(number)
        | ObjectId::Transition(number)
        | ObjectId::Marker(number)
        | ObjectId::Compound(number)
        | ObjectId::Table(number)
        | ObjectId::TrackedObject(number)
        | ObjectId::LinkGroup(number)
        | ObjectId::Instrument(number)
        | ObjectId::Pattern(number)
        | ObjectId::Note(number) => Some(*number),
        _ => None,
    }
}
