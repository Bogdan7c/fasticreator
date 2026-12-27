//! Описание языка: оно не врёт о том, что язык примет, чего потребует и что можно сделать прямо сейчас.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, VARIANT, command, read, run, spoil::spoil};
use document::{
    editor::Basis,
    model::{
        knowledge::Knowledge,
        project::{Place, Project},
        time::Time,
    },
};
use operations::{
    Aim, Operation, Query, Stage, availability, capabilities, field_path,
    language::{DESCRIPTIVE, UNDERSTOOD, description, fits_input},
    probe, rights_of,
};
use protocol::{Availability, CapabilityKind, Command, ObjectId, Right};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[test]
fn every_operation_and_reading_is_described() {
    let all = capabilities();
    let names: BTreeSet<_> = all.iter().map(|own| own.id.as_str()).collect();
    let operations = Operation::all().map(|own| own.name);
    let expected: BTreeSet<_> = operations
        .chain(Query::LIST.iter().map(|own| own.name))
        .collect();
    assert_eq!(names, expected);
    assert_eq!(all.len(), names.len(), "имя досталось двум возможностям");
    for one in &all {
        assert!(one.summary.ends_with('.'), "{}: без описания", one.id);
        assert!(
            one.input.is_object() && one.output.is_object(),
            "{}",
            one.id
        );
        let wants_history = one.kind == CapabilityKind::Command;
        assert_eq!(
            one.history == protocol::HistoryEffect::OneStep,
            wants_history
        );
    }
}

/// Каждое поле входа и ответа без описания — загадка. Описание есть у поля или у его типа.
#[test]
fn every_word_of_the_schemas_is_known() {
    let description = description();
    let mut unknown = BTreeSet::new();
    for place in ["input_types", "output_types", "commands", "readings"] {
        let is_table = place.ends_with("_types");
        schema_words(&description[place], is_table, &mut |word| {
            let is_known = UNDERSTOOD.contains(&word) || DESCRIPTIVE.contains(&word);
            if !is_known {
                unknown.insert(word.to_owned());
            }
        });
    }
    // Слова самого файла вокруг схем.
    for own in [
        "about",
        "common_refusals",
        "creates",
        "example",
        "history",
        "input",
        "is_paged",
        "operations",
        "output",
        "queries",
        "refusals",
        "rights",
        "summary",
    ] {
        unknown.remove(own);
    }
    assert!(unknown.is_empty(), "сверка не понимает: {unknown:?}");
}

/// Имена полей, вариантов и примеры словами схемы не считаются.
fn schema_words(value: &Value, is_table: bool, tell: &mut impl FnMut(&str)) {
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                if !is_table {
                    tell(name);
                }
                if ["example", "default"].contains(&name.as_str()) && !is_table {
                    continue;
                }
                let holds_names = ["properties", "patternProperties", "operations", "queries"];
                schema_words(
                    field,
                    !is_table && holds_names.contains(&name.as_str()),
                    tell,
                );
            }
        }
        Value::Array(items) => items
            .iter()
            .for_each(|item| schema_words(item, false, tell)),
        _ => {}
    }
}

/// Разбор и схема согласны: что приняли типы, то описано схемой, а лишнее поле и чужой тип не проходят ни там, ни там.
#[test]
fn schemas_describe_what_is_really_read() {
    let demo = Demo::new();
    let mut wrong = Vec::new();
    let names = operations::Names::default();
    let around = operations::wire::Around {
        project: &demo.project,
        names: &names,
    };
    for operation in Operation::all() {
        let example = demo.example(operation).input;
        if !fits_input(operation.name, &example) {
            wrong.push(format!(
                "{}: схема не берёт пример {example}",
                operation.name
            ));
        }
        spoil(&example, &[], &mut |input| {
            let parsed = Operation::parse(operation.name, &input);
            let is_read = parsed.is_ok_and(|parsed| parsed.read(&around).is_ok());
            if is_read && !fits_input(operation.name, &input) {
                wrong.push(format!(
                    "{}: прочитано, а схема не берёт {input}",
                    operation.name
                ));
            }
            // Лишнее поле обязаны заметить оба: принятое молча, оно выглядело бы исполненным.
            if has_extra(&input) && is_read {
                wrong.push(format!("{}: лишнее поле принято {input}", operation.name));
            }
            if has_extra(&input) && fits_input(operation.name, &input) {
                wrong.push(format!(
                    "{}: схема берёт лишнее поле {input}",
                    operation.name
                ));
            }
        });
    }
    assert!(wrong.is_empty(), "{}: {}", wrong.len(), wrong.join("\n"));
}

/// Лишнее поле там, где о нём знает схема. Имена ручек зависят от клипа, запись проекта и вход вложенной операции
/// разбирают отдельно: про них схема молчит.
fn has_extra(value: &Value) -> bool {
    let open = ["values", "colors", "file", "input"];
    match value {
        Value::Object(fields) => {
            let mut fields = fields.iter();
            fields.any(|(name, field)| {
                let is_open = open.contains(&name.as_str());
                name == "nonsense" || (!is_open && has_extra(field))
            })
        }
        Value::Array(items) => items.iter().any(has_extra),
        _ => false,
    }
}

#[test]
fn a_right_is_asked_for_what_the_input_really_does() {
    let rights = |op: &str, input: Value| rights_of(op, &input).into_iter().collect::<Vec<_>>();
    let edit = Right::EditOwnVariant;
    assert_eq!(
        rights("clip.delete", json!({ "clips": ["clip:1"] })),
        [edit]
    );
    let file = json!({ "name": "a.mp4", "path": "/a.mp4", "has_video": true, "duration": "1s" });
    assert_eq!(
        rights("media.add", json!({ "file": file })),
        [edit, Right::ReadFiles]
    );
    let code = json!({ "description": "", "shaders": {} });
    let own = json!({ "clip": "clip:1", "effect": "effect:1", "code": code });
    assert_eq!(
        rights("effect.set_code", own.clone()),
        [edit, Right::CompileShaders]
    );
    let catalogue = json!({ "clip": "clip:1", "kind": { "named": { "name": "vignette" } } });
    assert_eq!(rights("effect.add", catalogue), [edit]);
    let own_effect = json!({ "clip": "clip:1", "kind": { "own": { "code": code } } });
    assert_eq!(
        rights("effect.add", own_effect),
        [edit, Right::CompileShaders]
    );
    // Группа прав не прячет.
    let group = json!({ "commands": [{ "op": "effect.set_code", "input": own }] });
    assert_eq!(rights("edit.group", group), [edit, Right::CompileShaders]);
    assert_eq!(rights("clip.list", json!({})), [Right::ReadProject]);
}

fn stage<'a>(project: &'a Project, knowledge: &'a Knowledge) -> Stage<'a> {
    Stage {
        snapshot: project,
        place: Place::MAIN,
        variant: VARIANT,
        basis: Basis::Final(knowledge),
    }
}

fn reason(availability: &Availability) -> &str {
    match availability {
        Availability::Ready => "ready",
        Availability::Refused(refusal) => refusal.reason.as_deref().unwrap(),
    }
}

/// Что можно сделать с титром, с роликом и с пустым местом: ответ даёт прогон, а не список правил.
#[test]
fn a_probe_says_what_can_be_done_with_the_selection() {
    let demo = Demo::new();
    let knowledge = Knowledge::default();
    let try_on = |role: &str, at: f64, operation: &str| {
        let aim = Aim {
            objects: vec![demo.name(role).parse::<ObjectId>().unwrap()],
            at: Time::try_from_secs_f64(at).unwrap(),
        };
        probe(stage(&demo.project, &knowledge), operation, &aim).unwrap()
    };
    for (role, operation, expected) in [
        ("clip:5", "title.set", "ready"),
        ("clip:5", "title.set_part_color", "ready"),
        ("clip:1", "title.set", "clip.not_text"),
        ("clip:1", "clip.split", "ready"),
        ("clip:1", "effect.set", "ready"),
        ("clip:1", "key.set", "ready"),
        ("clip:1", "mask.reshape", "ready"),
        ("clip:6", "shape.set", "ready"),
        ("clip:6", "copies.set", "ready"),
        ("clip:9", "look.add", "ready"),
        ("clip:9", "graphic.break_apart", "ready"),
        ("clip:5", "graphic.break_apart", "clip.not_compound"),
        // Масок у титра нет: виноват не вход, а выбранное.
        ("clip:5", "mask.reshape", "target.missing"),
        ("clip:5", "transition.remove", "target.missing"),
    ] {
        let tried = try_on(role, 1.5, operation);
        assert_eq!(
            reason(&tried.availability),
            expected,
            "{role} {operation}: {tried:?}"
        );
    }
    // Указатель стоит вне клипа: резать нечего.
    assert_eq!(
        reason(&try_on("clip:1", 9.0, "clip.split").availability),
        "clip.split_outside"
    );
    let missing = try_on("clip:5", 1.0, "mask.reshape").availability;
    let Availability::Refused(missing) = missing else {
        panic!("маски нет, а проба прошла");
    };
    assert_eq!(missing.details["expected"], "mask");
}

/// Проба и настоящая правка кончаются одинаково, а проект от пробы не меняется.
#[test]
fn a_probe_ends_as_the_edit_itself() {
    let demo = Demo::new();
    let locked = json!({ "track": demo.name("track:1"), "locked": true });
    let locked = run(&demo.project, &[command("track.set_locked", locked)])
        .unwrap()
        .document;
    let knowledge = Knowledge::default();
    let empty = Demo::empty();
    let (mut ready, mut refused) = (0, 0);
    for project in [&demo.project, &locked, &empty] {
        for role in [
            "clip:1", "clip:5", "clip:6", "clip:8", "clip:9", "track:4", "media:1",
        ] {
            let aim = Aim {
                objects: vec![demo.name(role).parse().unwrap()],
                at: Time::try_from_secs_f64(1.5).unwrap(),
            };
            for operation in Operation::all() {
                let before = project.clone();
                let tried = probe(stage(project, &knowledge), operation.name, &aim).unwrap();
                assert!(
                    before == *project,
                    "{}: проба изменила проект",
                    operation.name
                );
                if reason(&tried.availability) == "target.missing" {
                    continue;
                }
                let done = run(project, std::slice::from_ref(&tried.command));
                let same = availability(
                    stage(project, &knowledge),
                    std::slice::from_ref(&tried.command),
                );
                assert_eq!(tried.availability, same);
                match (&tried.availability, done) {
                    (Availability::Ready, Ok(_)) => ready += 1,
                    (Availability::Refused(said), Err(got)) if *said == got => refused += 1,
                    (said, got) => panic!("{} {role}: {said:?}, а вышло {got:?}", operation.name),
                }
                // Портить вход проба не вправе: такой отказ говорил бы о ней, а не о проекте.
                let is_malformed = reason(&tried.availability).starts_with("field.");
                assert!(!is_malformed, "{}: {:?}", operation.name, tried);
            }
        }
    }
    assert!(ready > 700 && refused > 200, "{ready} и {refused}");
}

/// Поля, которые документ сравнивает, описаны в ответе чтения: по имени изменённого свойства клиент находит значение.
#[test]
fn every_compared_field_is_in_the_answer_schema() {
    let description = description();
    let types = &description["output_types"];
    let view = |kind: &str| match kind {
        "clip" => "ClipView",
        "track" => "TrackView",
        "effect" => "EffectView",
        "mask" => "MaskView",
        "transition" => "TransitionView",
        "marker" => "MarkerView",
        "media" => "MediaView",
        "compound" => "GraphicView",
        "look" => "LookView",
        "format" => "FrameFormatView",
        "table" => "TableView",
        "tracked_object" => "TrackedObjectView",
        other => panic!("у вида «{other}» нет чтения"),
    };
    let mut lost = Vec::new();
    for (kind, fields) in document::model::project::compared_fields() {
        for field in fields {
            let path = field_path(common::sample(kind), field);
            if !leads_somewhere(&types[view(kind)], &path, types) {
                lost.push(format!("{kind}: {path}"));
            }
        }
    }
    assert!(lost.is_empty(), "в схеме чтения нет: {lost:?}");
}

fn leads_somewhere(schema: &Value, path: &str, types: &Value) -> bool {
    if path.is_empty() {
        return true;
    }
    let target = schema["$ref"]
        .as_str()
        .and_then(|link| link.rsplit('/').next());
    if target.is_some_and(|target| leads_somewhere(&types[target], path, types)) {
        return true;
    }
    let (step, rest) = path.split_once('.').unwrap_or((path, ""));
    let own = schema["properties"].get(step);
    if own.is_some_and(|own| leads_somewhere(own, rest, types)) {
        return true;
    }
    ["anyOf", "oneOf", "allOf"].iter().any(|word| {
        let mut parts = schema[*word].as_array().into_iter().flatten();
        parts.any(|part| leads_somewhere(part, path, types))
    })
}

/// Проверка самого инструмента: пример, который меняет чужое поле, не прошёл бы незамеченным.
#[test]
fn a_command_made_by_the_schema_alone_edits_the_project() {
    let demo = Demo::new();
    let set = capabilities()
        .into_iter()
        .find(|own| own.id == "clip.set_look")
        .unwrap();
    // Клиент видит только схему: имена полей, единицу и пределы берёт из неё.
    let look = &set.input["$defs"]["Look"]["properties"];
    let opacity = &look["opacity"];
    assert_eq!(
        (&opacity["x-unit"], &opacity["x-maximum"]),
        (&json!("percent"), &json!(100.0))
    );
    let input = json!({ "clip": demo.name("clip:2"), "look": { "opacity": 40 } });
    let done = run(
        &demo.project,
        &[Command {
            op: set.id,
            input,
            created_as: None,
        }],
    )
    .unwrap();
    let clip = read(
        &done.document,
        "object.get",
        &json!({ "object": demo.name("clip:2") }),
    );
    assert_eq!(clip["look"]["opacity"], 40.0);
}
