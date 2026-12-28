//! Проект, на котором испытывают весь язык. Он сам собран пакетом языка, поэтому заодно проверяет его.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]
pub mod random;
pub mod spoil;

use document::{
    editor::{Basis, EditorController},
    model::{
        difference::DocumentObject,
        ids::{
            ClipId, CompoundId, EffectId, InstrumentId, MarkerId, MaskId, MediaId, NoteId,
            ObjectId as ObjectNumber, PatternId, TableId, TrackId, TransitionId,
        },
        knowledge::Knowledge,
        project::{Place, Project, SequenceId},
        settings::ProjectSettings,
    },
};
use operations::{Description, Performed, Shelf, Stage, perform};
use property::Id;
use protocol::{Command, ObjectId, ObjectKind, Page, Refusal, VariantId};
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

/// Команды демо-проекта, какими они лежат в файле.
pub fn written() -> Vec<Command> {
    serde_json::from_str(include_str!("demo.json")).unwrap()
}

impl Demo {
    pub fn empty() -> Project {
        Project::new(ProjectSettings::default())
    }

    /// Проект, каким его собирает один записанный пакет.
    pub fn package() -> Performed {
        let commands = written();
        run(&Self::empty(), &commands).unwrap_or_else(|refusal| {
            let command = refusal.command.map(|index| &commands[index]);
            panic!("демо не собралось: {refusal:?}\n{command:?}")
        })
    }

    pub fn new() -> Self {
        let done = Self::package();
        let created = |label: &str, kind: ObjectKind, which: usize| {
            let own = done.report.created.iter();
            let mut own = own.filter(|named| named.name.as_deref() == Some(label));
            let found = own
                .by_ref()
                .filter(|named| named.object.kind() == kind)
                .nth(which);
            let found = found.unwrap_or_else(|| panic!("нет {kind:?} №{which} у «{label}»"));
            found.object.to_string()
        };
        let mut roles = BTreeMap::new();
        for named in &done.report.created {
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
            ("track:5", "clip:25", ObjectKind::Track, 0),
            ("instrument:1", "clip:25", ObjectKind::Instrument, 0),
            ("instrument:2", "clip:27", ObjectKind::Instrument, 0),
            ("pattern:1", "clip:25", ObjectKind::Pattern, 0),
            ("note:1", "clip:25", ObjectKind::Note, 0),
            ("note:2", "clip:25", ObjectKind::Note, 1),
            ("note:3", "clip:25", ObjectKind::Note, 2),
        ] {
            roles.insert(role.to_owned(), created(label, kind, which));
        }
        let lut = json!({ "object": roles["effect:2"] });
        let lut = read(&done.document, "object.get", &lut)["kind"]["lut"]["print"].clone();
        roles.insert("lut:1".to_owned(), lut.as_str().unwrap().to_owned());
        let mut demo = Self {
            project: done.document,
            roles,
        };
        demo.name_knobs();
        demo.write_outside();
        demo.differ_in_look_and_format();
        // Собрано пробами, а дальше это открытый проект: номера его объектов выданы.
        let opened = EditorController::new(demo.project);
        demo.project = opened.confirmed_document().clone();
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
        let input = self.cast((operation.example)());
        command(operation.name, input)
    }

    /// Настоящее имя роли.
    pub fn name<'a>(&'a self, role: &'a str) -> &'a str {
        self.roles.get(role).map_or(role, String::as_str)
    }

    /// Место внутри графики с такой ролью.
    pub fn inside(&self, graphic: &str) -> Place {
        let Ok(ObjectId::Compound(number)) = self.name(graphic).parse() else {
            panic!("«{graphic}» — не графика");
        };
        Place::of(SequenceId::Compound(CompoundId::from_value(number)))
    }

    /// Команда с настоящими именами вместо ролей.
    pub fn casted(&self, command: &Command) -> Command {
        Command {
            input: self.cast(command.input.clone()),
            ..command.clone()
        }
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

/// Все объекты главного монтажа и полок: на них пробуют чтения и чужие ссылки.
pub fn objects(project: &Project) -> Vec<ObjectId> {
    let mut found = vec![ObjectId::Project];
    let note = |found: &mut Vec<ObjectId>, answer: &Value| {
        for object in names_in(answer) {
            if !found.contains(&object) {
                found.push(object);
            }
        }
    };
    for list in [
        "media.list",
        "clip.list",
        "transition.list",
        "marker.list",
        "graphic.list",
        "table.list",
        "tracked_object.list",
        "format.list",
        "instrument.list",
        "pattern.list",
    ] {
        note(&mut found, &read(project, list, &json!({})));
    }
    // Ноты перечисляет сам паттерн.
    let patterns = found
        .iter()
        .filter(|name| matches!(name, ObjectId::Pattern(_)));
    for pattern in patterns.cloned().collect::<Vec<_>>() {
        let input = json!({ "pattern": pattern });
        note(&mut found, &read(project, "pattern.notes", &input));
    }
    let mut seen = 0;
    while seen < found.len() {
        let input = json!({ "object": found[seen] });
        note(&mut found, &read(project, "object.get", &input));
        seen += 1;
    }
    found
}

fn names_in(value: &Value) -> Vec<ObjectId> {
    match value {
        Value::String(text) => text.parse().into_iter().collect(),
        Value::Array(items) => items.iter().flat_map(names_in).collect(),
        Value::Object(fields) => fields.values().flat_map(names_in).collect(),
        _ => Vec::new(),
    }
}

/// Чтение главного монтажа одной страницей. Объект другого монтажа — `null`.
pub fn read(project: &Project, query: &str, input: &Value) -> Value {
    read_at(project, Place::MAIN, query, input)
}

/// То же в этом месте проекта.
pub fn read_at(project: &Project, place: Place, query: &str, input: &Value) -> Value {
    let page = Page {
        most: 2000,
        after: None,
    };
    let shelf = Shelf {
        document: project,
        knowledge: &Knowledge::default(),
        place,
    };
    let read = operations::answer(shelf, query, input, Some(&page));
    read.map_or(Value::Null, |answer| answer.items)
}

/// Объект нужного вида: путь к полю от номера не зависит.
pub fn sample(kind: &str) -> DocumentObject {
    let one = 1;
    match kind {
        "clip" => DocumentObject::Clip(ClipId::from_value(one)),
        "track" => DocumentObject::Track(TrackId::from_value(one)),
        "effect" => DocumentObject::Effect(EffectId::from_value(one)),
        "mask" => DocumentObject::Mask(MaskId::from_value(one)),
        "transition" => DocumentObject::Transition(TransitionId::from_value(one)),
        "marker" => DocumentObject::Marker(MarkerId::from_value(one)),
        "media" => DocumentObject::Media(MediaId::from_value(one)),
        "compound" => DocumentObject::Compound(CompoundId::from_value(one)),
        "look" => DocumentObject::Look {
            compound: CompoundId::from_value(one),
            look: Id::new("look-1").unwrap(),
        },
        "format" => DocumentObject::Format(Id::new("format-1").unwrap()),
        "table" => DocumentObject::Table(TableId::from_value(one)),
        "tracked_object" => DocumentObject::Tracked(ObjectNumber::from_value(one)),
        "instrument" => DocumentObject::Instrument(InstrumentId::from_value(one)),
        "pattern" => DocumentObject::Pattern(PatternId::from_value(one)),
        "note" => DocumentObject::Note(NoteId::from_value(one)),
        other => panic!("вида «{other}» проверка не знает"),
    }
}
