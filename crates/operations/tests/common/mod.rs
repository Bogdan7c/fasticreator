//! Проект, на котором испытывают весь язык. Он сам собран пакетом языка, поэтому заодно проверяет его.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]
use document::{
    editor::Basis,
    model::{
        ids::{ClipId, CompoundId},
        knowledge::Knowledge,
        project::{Place, Project, SequenceId},
        settings::ProjectSettings,
    },
    project_file::{ProjectRecord, encode},
};
use operations::{Description, Performed, Stage, perform};
use property::Id;
use protocol::{Command, ObjectId, ObjectKind, Refusal, VariantId};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const VARIANT: VariantId = VariantId(1);

pub fn stage<'a>(snapshot: &'a Project, knowledge: &'a Knowledge) -> Stage<'a> {
    Stage {
        snapshot,
        place: Place::MAIN,
        variant: VARIANT,
        basis: Basis::Final(knowledge),
    }
}

pub fn run(project: &Project, commands: &[Command]) -> Result<Performed, Refusal> {
    run_at(project, Place::MAIN, commands)
}

pub fn run_at(project: &Project, place: Place, commands: &[Command]) -> Result<Performed, Refusal> {
    let knowledge = Knowledge::default();
    let stage = Stage {
        place,
        ..stage(project, &knowledge)
    };
    perform(stage, commands)
}

pub fn command(op: &str, input: Value) -> Command {
    Command {
        op: op.to_owned(),
        input,
        created_as: None,
    }
}

/// Проект и имена его объектов: роль из примеров языка — настоящее имя.
pub struct Demo {
    pub project: Project,
    pub roles: BTreeMap<String, String>,
}

impl Demo {
    pub fn empty() -> Project {
        Project::new(ProjectSettings::default())
    }

    /// Проект, каким его собирает один записанный пакет.
    pub fn package() -> Performed {
        let commands: Vec<Command> = serde_json::from_str(include_str!("demo.json")).unwrap();
        run(&Self::empty(), &commands).unwrap_or_else(|refusal| {
            let command = refusal.command.map(|index| &commands[index]);
            panic!("демо не собралось: {refusal:?}\n{command:?}")
        })
    }

    pub fn new() -> Self {
        let done = Self::package();
        let created = |label: &str, kind: ObjectKind, which: usize| {
            let own = done.created.iter();
            let mut own = own.filter(|named| named.name.as_deref() == Some(label));
            let found = own
                .by_ref()
                .filter(|named| named.object.kind() == kind)
                .nth(which);
            let found = found.unwrap_or_else(|| panic!("нет {kind:?} №{which} у «{label}»"));
            found.object.to_string()
        };
        let mut roles = BTreeMap::new();
        for named in &done.created {
            let Some(label) = named.name.as_deref() else {
                continue;
            };
            let Ok(role) = label.parse::<ObjectId>() else {
                continue;
            };
            roles.insert(label.to_owned(), created(label, role.kind(), 0));
        }
        for (role, label, kind, which) in [
            ("track:1", "clip:1", ObjectKind::Track, 0),
            ("track:4", "clip:1", ObjectKind::Track, 1),
            ("track:3", "clip:5", ObjectKind::Track, 0),
            ("track:2", "clip:6", ObjectKind::Track, 0),
            ("clip:4", "clip:1", ObjectKind::Clip, 1),
            ("motion:1", "clip:5", ObjectKind::Motion, 0),
            ("compound:1", "clip:9", ObjectKind::Compound, 0),
        ] {
            roles.insert(role.to_owned(), created(label, kind, which));
        }
        let mut demo = Self {
            project: done.document,
            roles,
        };
        demo.name_knobs();
        demo.write_outside();
        demo.differ_in_look_and_format();
        demo
    }

    /// Имена ручек, в которых есть номер: булавки и того, что графика показывает снаружи.
    fn name_knobs(&mut self) {
        let Ok(ObjectId::Pin { pin, .. }) = self.name("pin:6/1").parse() else {
            panic!("булавка зовётся не по-булавочному");
        };
        let outside = self.project.compounds()[0].outside();
        let outside = outside.first().expect("текст внутри графики вынесен сам");
        let outside = outside.id.as_str().to_owned();
        self.roles.insert("pin-1".to_owned(), format!("pin-{pin}"));
        self.roles.insert("outside-1".to_owned(), outside);
    }

    /// У одной из двух копий графики текст снаружи свой.
    fn write_outside(&mut self) {
        let input = self.cast(json!({
            "clip": "clip:9", "values": { "outside-1": { "words": "Гость" } },
        }));
        let done = run(&self.project, &[command("outside.set", input)]);
        self.project = done.unwrap().document;
    }

    /// Во втором виде графики и во втором формате кадра у клипов есть своё.
    fn differ_in_look_and_format(&mut self) {
        let clip = |demo: &Self, role: &str, look: Value| {
            command(
                "clip.set_look",
                json!({ "clip": demo.name(role), "look": look }),
            )
        };
        let Ok(ObjectId::Look { compound, look }) = self.name("look:1/look-2").parse() else {
            panic!("вид зовётся не по-видовому");
        };
        let look = Place {
            look: Id::new(look.as_str()),
            ..Place::of(SequenceId::Compound(CompoundId::from_value(compound)))
        };
        let faded = clip(self, "clip:19", json!({ "opacity": 50 }));
        self.project = run_at(&self.project, look, &[faded]).unwrap().document;
        let Ok(ObjectId::Format(format)) = self.name("format:format-1").parse() else {
            panic!("формат зовётся не по-форматному");
        };
        let format = Place {
            format: Id::new(format.as_str()),
            ..Place::MAIN
        };
        let moved = clip(self, "clip:1", json!({ "position_x": 40 }));
        self.project = run_at(&self.project, format, &[moved]).unwrap().document;
    }

    /// Пример операции, готовый к исполнению.
    pub fn example(&self, operation: &Description) -> Command {
        let mut input = self.cast((operation.example)());
        if operation.name == "template.accept" {
            // Шаблон в пример целиком не положить: его пишет сама программа.
            let Ok(ObjectId::Clip(clip)) = self.name("clip:9").parse() else {
                panic!("графика зовётся не по-клиповому");
            };
            let knowledge = Knowledge::default();
            let parcel = self.project.parcel_of(ClipId::from_value(clip), &knowledge);
            let file = encode(ProjectRecord::excerpt(&parcel.unwrap())).unwrap();
            input["template"]["parcel"]["file"] = serde_json::from_slice(&file).unwrap();
        }
        command(operation.name, input)
    }

    /// Настоящее имя роли.
    pub fn name<'a>(&'a self, role: &'a str) -> &'a str {
        self.roles.get(role).map_or(role, String::as_str)
    }

    /// Вход примера с настоящими именами вместо ролей.
    pub fn cast(&self, input: Value) -> Value {
        match input {
            Value::String(text) => Value::String(self.name(&text).to_owned()),
            Value::Array(items) => items.into_iter().map(|item| self.cast(item)).collect(),
            Value::Object(fields) => fields
                .into_iter()
                .map(|(name, value)| (self.name(&name).to_owned(), self.cast(value)))
                .collect(),
            plain => plain,
        }
    }
}
