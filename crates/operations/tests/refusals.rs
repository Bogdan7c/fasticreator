//! Отказы: у каждого есть имя причины, команда, поле и объект, а список причин операции — тот, что бывает на деле.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, command, run, run_at, spoil::spoil};
use document::model::{
    ids::{ClipId, CompoundId},
    knowledge::Question,
    project::{Place, Project, SequenceId},
    time::Time,
};
use operations::{
    Description, Operation, Query, fault_of_waiting,
    language::{COMMON_READING_REFUSALS, COMMON_REFUSALS},
    reasons,
};
use protocol::{Command, ObjectId, Refusal, RefusalCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    panic,
    sync::Mutex,
    thread,
};

/// Проекты, на которых пробуют плохой вход: обычный, запертый, внутренности графики и пустой.
struct Grounds {
    demo: Demo,
    locked: Project,
    /// Таблица здесь идёт за своим файлом.
    followed: Project,
    inside: Place,
    objects: Vec<ObjectId>,
}

impl Grounds {
    fn new() -> Self {
        let demo = Demo::new();
        let lock = demo.project.tracks().iter().map(|track| {
            let track = ObjectId::Track(track.id().value()).to_string();
            command(
                "track.set_locked",
                json!({ "track": track, "locked": true }),
            )
        });
        let locked = run(&demo.project, &lock.collect::<Vec<_>>()).unwrap();
        let file = json!({ "path": "/project/sales.csv", "is_followed": true });
        let follow = json!({ "table": demo.name("table:1"), "file": file });
        let followed = run(&demo.project, &[command("table.set_file", follow)]).unwrap();
        let objects = common::objects(&demo.project);
        Self {
            locked: locked.document,
            followed: followed.document,
            inside: demo.inside("compound:1"),
            objects,
            demo,
        }
    }

    fn refusals_of(&self, operation: &Description) -> Vec<(Command, Refusal)> {
        let example = self.demo.example(operation);
        let mut inputs = Vec::new();
        spoil(&example.input, &self.objects, &mut |input| {
            inputs.push(input)
        });
        let spoilt = inputs.into_iter().map(|input| Command {
            input,
            ..example.clone()
        });
        let spoilt: Vec<_> = spoilt.collect();
        let main = &self.demo.project;
        let empty = Demo::empty();
        let mut attempts: Vec<(&Project, Place, Vec<Command>)> = vec![
            (&self.locked, Place::MAIN, vec![example.clone()]),
            (&self.followed, Place::MAIN, vec![example.clone()]),
            (main, self.inside, vec![example.clone()]),
            (&empty, Place::MAIN, vec![example.clone()]),
            // Повторённая команда чаще всего находит место занятым, а объект — убранным.
            (main, Place::MAIN, vec![example.clone(), example.clone()]),
        ];
        attempts.extend(spoilt.into_iter().map(|one| (main, Place::MAIN, vec![one])));
        let refused = attempts
            .into_iter()
            .filter_map(|(project, place, commands)| {
                let done = panic::catch_unwind(|| run_at(project, place, &commands));
                let Ok(done) = done else {
                    eprintln!("PANIC {commands:?}");
                    return None;
                };
                let refusal = done.err()?;
                let index = refusal.command.expect("у отказа есть номер команды");
                Some((commands[index].clone(), refusal))
            });
        refused.collect()
    }
}

/// Причины, которые операции отдают на деле.
fn met() -> BTreeMap<&'static str, Vec<(Command, Refusal)>> {
    let grounds = Grounds::new();
    let queue = Mutex::new(Operation::all().collect::<Vec<_>>());
    let met = Mutex::new(BTreeMap::new());
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(4, usize::from) {
            scope.spawn(|| {
                loop {
                    let next = queue.lock().unwrap().pop();
                    let Some(operation) = next else { break };
                    let refused = grounds.refusals_of(operation);
                    met.lock().unwrap().insert(operation.name, refused);
                }
            });
        }
    });
    met.into_inner().unwrap()
}

/// Отказ, до которого простой порчей входа не дойти: ему нужна подготовка.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Refused {
    reason: String,
    #[serde(default)]
    field: Option<String>,
    #[serde(default)]
    object: Option<String>,
    #[serde(default)]
    details: BTreeMap<String, Value>,
    #[serde(default)]
    inside: Option<String>,
    #[serde(default)]
    prepare: Vec<Command>,
    /// Сколько раз повторить команду: отказать обязана последняя.
    #[serde(default = "once")]
    repeat: usize,
    command: Command,
}

const fn once() -> usize {
    1
}

fn refused_on_purpose() -> Vec<Refused> {
    serde_json::from_str(include_str!("common/refused.json")).unwrap()
}

impl Refused {
    fn happen(&self, demo: &Demo) -> Refusal {
        let place = self
            .inside
            .as_ref()
            .map_or(Place::MAIN, |graphic| demo.inside(graphic));
        let last = std::iter::repeat_n(&self.command, self.repeat);
        let commands = self
            .prepare
            .iter()
            .chain(last)
            .map(|command| demo.casted(command));
        let commands: Vec<_> = commands.collect();
        let refusal = run_at(&demo.project, place, &commands).err();
        let refusal = refusal.unwrap_or_else(|| panic!("{}: отказа не было", self.reason));
        assert_eq!(
            refusal.command,
            Some(commands.len() - 1),
            "{}: {refusal:?}",
            self.reason
        );
        refusal
    }
}

#[test]
fn a_refusal_names_the_reason_the_command_the_field_and_the_object() {
    let demo = Demo::new();
    let mut wrong = Vec::new();
    for refused in refused_on_purpose() {
        let refusal = refused.happen(&demo);
        let object = refused
            .object
            .as_deref()
            .map(|role| demo.name(role).to_owned());
        let got = (
            refusal.reason.as_deref(),
            refusal.field.as_deref(),
            refusal.object.as_ref().map(ToString::to_string),
        );
        let wanted = (
            Some(refused.reason.as_str()),
            refused.field.as_deref(),
            object,
        );
        for (name, value) in &refused.details {
            if refusal.details.get(name) != Some(value) {
                let details = &refusal.details;
                wrong.push(format!(
                    "{}: {name} — не {value}: {details:?}",
                    refused.reason
                ));
            }
        }
        if got != wanted {
            wrong.push(format!("ждали {wanted:?}, вышло {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_operation_names_exactly_the_refusals_it_gives() {
    let common: BTreeSet<_> = COMMON_REFUSALS.iter().copied().collect();
    let met = met();
    let demo = Demo::new();
    let on_purpose = refused_on_purpose();
    let mut wrong = Vec::new();
    for operation in Operation::all() {
        let on_purpose = on_purpose
            .iter()
            .filter(|own| own.command.op == operation.name);
        let on_purpose = on_purpose.map(|own| own.happen(&demo));
        let spoilt = met[operation.name]
            .iter()
            .map(|(_, refusal)| refusal.clone());
        let refusals: Vec<_> = spoilt.chain(on_purpose).collect();
        let given: BTreeSet<&str> = refusals
            .iter()
            .map(|refusal| refusal.reason.as_deref().expect("причина названа всегда"))
            .filter(|reason| !common.contains(reason))
            .collect();
        let named: BTreeSet<&str> = operation.refusals.iter().copied().collect();
        if given != named {
            wrong.push(format!(
                "{} {}",
                operation.name,
                given.into_iter().collect::<Vec<_>>().join(" ")
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Причины, которых операция дать не может: их называет не она.
const NOT_FROM_OPERATIONS: &[(&str, &str)] = &[
    (reasons::PACKAGE_EMPTY, "пакет целиком"),
    (reasons::MEDIA_NUMBER_TAKEN, "чтение файла проекта"),
    (reasons::LINK_TRIM_UNSUPPORTED, "план жеста окна"),
    (reasons::LINK_TRACK_LOCKED, "план жеста окна"),
    (reasons::GESTURE_OPEN, "ядро: идёт чужой жест"),
    (reasons::NUMBERS_TAKEN, "ядро: документ успел измениться"),
    (reasons::TARGET_MISSING, "проба возможности"),
];

#[test]
fn every_reason_of_the_language_has_an_owner() {
    let of_operations = Operation::all().flat_map(|own| own.refusals);
    let of_readings = Query::LIST.iter().flat_map(|own| own.refusals);
    let common = COMMON_REFUSALS.iter().chain(COMMON_READING_REFUSALS);
    let known = of_operations.chain(of_readings).chain(common);
    let elsewhere = NOT_FROM_OPERATIONS.iter().map(|(reason, _)| reason);
    let owned: BTreeSet<_> = known.chain(elsewhere).copied().collect();
    let all = reasons::ALL.iter().map(|own| own.name);
    let orphans: Vec<_> = all.filter(|name| !owned.contains(name)).collect();
    assert!(orphans.is_empty(), "ничьи причины: {orphans:?}");
}

/// Место, которого нет, называет сам адрес: ни одна команда ещё не разобрана.
#[test]
fn a_place_that_is_gone_is_named_by_its_part() {
    let demo = Demo::new();
    let marker = command("marker.add", json!({ "at": "3s" }));
    let absent = property::Id::new("nowhere").unwrap();
    let graphic = demo.inside("compound:1");
    for (place, reason) in [
        (
            Place::of(SequenceId::Compound(CompoundId::from_value(999_999))),
            "place.sequence_gone",
        ),
        (
            Place {
                look: Some(absent),
                ..graphic
            },
            "place.look_gone",
        ),
        (
            Place {
                format: Some(absent),
                ..Place::MAIN
            },
            "place.format_gone",
        ),
    ] {
        let refusal = run_at(&demo.project, place, std::slice::from_ref(&marker)).unwrap_err();
        assert_eq!(refusal.reason.as_deref(), Some(reason));
        assert_eq!(refusal.code, RefusalCode::NotFound);
    }
    let empty = run(&demo.project, &[]).unwrap_err();
    assert_eq!(
        (empty.reason.as_deref(), empty.command),
        (Some("package.empty"), None)
    );
    let unknown = run(&demo.project, &[command("clip.explode", json!({}))]).unwrap_err();
    assert_eq!(unknown.code, RefusalCode::UnknownOperation);
    assert_eq!(unknown.command, Some(0));
}

/// Правка, которой нужен непосчитанный ответ, не портится молча, а называет, чего ждать.
#[test]
fn an_edit_that_waits_for_an_answer_says_for_which() {
    let clip = ClipId::from_value(7);
    let at = Time::try_from_secs_f64(1.5).unwrap();
    let refusal = Refusal::from(fault_of_waiting(&[Question::Fall { clip, at }]));
    assert_eq!(refusal.code, RefusalCode::NotReady);
    assert!(refusal.may_retry());
    let waiting = json!([{ "about": "physics", "clip": "clip:7", "at": "1.5s" }]);
    assert_eq!(refusal.details["waiting_for"], waiting);
}
