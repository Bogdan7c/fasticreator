//! Описание языка: оно не врёт о том, что язык примет, чего потребует и что можно сделать прямо сейчас.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, VARIANT, command, read, run, spoil::spoil};
use document::{
    editor::Basis,
    model::{
        knowledge::Knowledge,
        project::{Clip, Place, Project},
        time::Time,
    },
    project_file::{ProjectRecord, encode, encode_fragment},
};
use operations::{
    Aim, Operation, Query, Stage, access_of, availability, capabilities, field_path, label_of,
    language::{DESCRIPTIVE, UNDERSTOOD, description, fits_input},
    probe, rights_of, settle_files,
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
            let is_known = UNDERSTOOD.contains(&word)
                || DESCRIPTIVE.contains(&word)
                || description["marks"].get(word).is_some();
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
        "document_rules",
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

/// Чужая программа видит пометку только в файле языка: там же она должна узнать и что та значит.
#[test]
fn every_mark_is_explained_with_all_its_words() {
    fn values(value: &Value, tell: &mut impl FnMut(&str, &Value)) {
        match value {
            Value::Object(fields) => {
                for (name, field) in fields {
                    tell(name, field);
                    values(field, tell);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| values(item, tell)),
            _ => {}
        }
    }
    let description = description();
    let marks = description["marks"].as_object().unwrap();
    let mut met = BTreeSet::new();
    for place in ["input_types", "output_types", "commands", "readings"] {
        values(&description[place], &mut |word, value| {
            let Some(meaning) = marks.get(word) else {
                return;
            };
            met.insert(word.to_owned());
            // Закрытые слова пометки объяснены там же.
            if ["x-unit", "x-clock"].contains(&word) {
                let (value, meaning) = (value.as_str().unwrap(), meaning.as_str().unwrap());
                let mut words =
                    meaning.split(|letter: char| !letter.is_alphanumeric() && letter != '_');
                assert!(
                    words.any(|own| own == value),
                    "{word}: «{value}» не объяснено"
                );
            }
        });
    }
    let idle: Vec<_> = marks.keys().filter(|name| !met.contains(*name)).collect();
    assert!(idle.is_empty(), "объяснены, но не встречаются: {idle:?}");
}

/// Для JSON «1.0» и «1» — одно число, и многие языки пишут первое.
#[test]
fn a_whole_number_may_be_written_with_a_point() {
    let demo = Demo::new();
    let with_row = |row: Value| {
        let input = demo.cast(json!({ "table": "table:1", "row": row }));
        assert_eq!(
            fits_input("table.insert_row", &input),
            row.as_f64().unwrap().fract() == 0.0
        );
        run(&demo.project, &[command("table.insert_row", input)])
    };
    let whole = with_row(json!(1)).unwrap();
    assert!(with_row(json!(1.0)).unwrap().document == whole.document);
    let refused = with_row(json!(1.5)).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("value.wrong_type"));
    let size = json!({ "width": 5e9, "height": 1080 });
    let input = json!({ "settings": { "frame_size": size } });
    let far = run(&demo.project, &[command("project.set", input)]).unwrap_err();
    assert_eq!(far.reason.as_deref(), Some("value.out_of_range"));
    assert_eq!(far.details["most"], u32::MAX);
}

/// Чего ждать от поля, которое не назвали, видно из схемы. И это правда: названное умолчание разбирается в ту же
/// команду, что и пропущенное поле.
#[test]
fn an_unnamed_field_is_what_the_schema_promises() {
    let description = description();
    let mut nameless = BTreeSet::new();
    for (name, schema) in description["input_types"].as_object().unwrap() {
        // Таблицы ручек: не названная ручка остаётся как была.
        if schema.get("x-knobs").is_none() {
            let mut tell = |field: &str| {
                nameless.insert(format!("{name}.{field}"));
            };
            nameless_fields(schema, &mut tell);
        }
    }
    let operations = description["commands"]["operations"].as_object().unwrap();
    for (name, operation) in operations {
        let mut tell = |field: &str| {
            nameless.insert(format!("{name}.{field}"));
        };
        nameless_fields(&operation["input"], &mut tell);
    }
    let examples = operations.iter();
    let examples = examples.map(|(name, own)| (name.clone(), own["example"].clone()));
    let written = common::written().into_iter();
    let mut compared = 0;
    for (name, short) in examples.chain(written.map(|own| (own.op, own.input))) {
        let (operation, short) = (&operations[&name], &short);
        let name = name.as_str();
        let read = Operation::parse(name, short).unwrap();
        for (path, usual) in left_out(&operation["input"], short, &description["input_types"]) {
            let mut full = short.clone();
            let place = full.pointer_mut(&path.0).unwrap();
            place[&path.1] = usual.clone();
            let named = Operation::parse(name, &full);
            let named = named.unwrap_or_else(|_| panic!("{name}: {full} не разобралось"));
            assert!(read == named, "{name}: {}/{} не {usual}", path.0, path.1);
            compared += 1;
        }
    }
    assert!(nameless.is_empty(), "умолчание не названо: {nameless:#?}");
    assert!(compared > 400, "сверено всего {compared}");
}

fn nameless_fields(schema: &Value, tell: &mut impl FnMut(&str)) {
    match schema {
        Value::Object(rules) => {
            let required = rules.get("required").and_then(Value::as_array);
            let is_required =
                |name: &str| required.is_some_and(|all| all.iter().any(|own| own == name));
            for (word, rule) in rules {
                match rule {
                    Value::Object(fields) if word == "properties" => {
                        for (name, field) in fields {
                            if !is_required(name) && field.get("default").is_none() {
                                tell(name);
                            }
                            nameless_fields(field, tell);
                        }
                    }
                    _ if word != "default" => nameless_fields(rule, tell),
                    _ => {}
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| nameless_fields(item, tell)),
        _ => {}
    }
}

/// Поля, которых во входе нет, хотя схема их знает: место, имя и обещанное умолчание.
fn left_out(schema: &Value, input: &Value, types: &Value) -> Vec<((String, String), Value)> {
    fn walk(
        schema: &Value,
        input: &Value,
        types: &Value,
        path: &str,
        found: &mut Vec<((String, String), Value)>,
    ) {
        if let Some(target) = schema.get("$ref").and_then(Value::as_str) {
            let name = target.trim_start_matches("#/input_types/");
            walk(&types[name], input, types, path, found);
        }
        for word in ["anyOf", "oneOf"] {
            for part in schema
                .get(word)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                // Вариант узнают по имени: у перечисления оно — единственное обязательное поле.
                let required = part.get("required").and_then(Value::as_array);
                let is_this = required.is_none_or(|all| {
                    all.iter()
                        .all(|name| input.get(name.as_str().unwrap()).is_some())
                });
                if is_this {
                    walk(part, input, types, path, found);
                }
            }
        }
        match input {
            // Ссылку на созданное раньше разбирают вместе с пакетом: пока это просто запись.
            Value::Object(own) if own.contains_key("$created") => {}
            Value::Object(own) => {
                let Some(fields) = schema.get("properties").and_then(Value::as_object) else {
                    return;
                };
                for (name, field) in fields {
                    match (own.get(name), field.get("default")) {
                        (Some(value), _) => {
                            walk(field, value, types, &format!("{path}/{name}"), found);
                        }
                        (None, Some(usual)) => {
                            found.push(((path.to_owned(), name.clone()), usual.clone()));
                        }
                        (None, None) => {}
                    }
                }
            }
            Value::Array(items) => {
                let Some(schema) = schema.get("items") else {
                    return;
                };
                for (index, item) in items.iter().enumerate() {
                    walk(schema, item, types, &format!("{path}/{index}"), found);
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(schema, input, types, "", &mut found);
    found
}

/// Строки ответов, в которых слов человека не бывает: их пишет программа. Всякая другая строка без пометки `x-content` —
/// утечка: её увидел бы и тот, кому тексты читать нельзя.
const WORDS_OF_THE_PROGRAM: &[&str] = &[
    // Отпечатки содержимого.
    "Effect.print",
    "EffectDescription.print",
    "EffectKindView.print",
    "LutTable.print",
    "PathRange.print",
    "SheetView.print",
    // Подписи и единицы ручек, которые знает сама программа.
    "EffectDescription.about",
    "EffectDescription.title",
    "InstrumentDescription.about",
    "InstrumentDescription.title",
    "KnobDescription.about",
    "KnobDescription.title",
    "KnobFamily.family",
    "KnobShape.unit",
    // Числа, записанные буквами.
    "LutStage.colors",
    "ObjectFix.cells",
    // Знак между тройками цифр.
    "NumberFormat.grouping",
];

#[test]
fn a_string_of_an_answer_is_hidden_or_belongs_to_the_program() {
    /// Строка без закрытого списка слов и без образца: в ней может стоять что угодно.
    fn is_free(schema: &Value) -> bool {
        let kind = &schema["type"];
        let is_text = kind == "string"
            || kind
                .as_array()
                .is_some_and(|all| all.contains(&json!("string")));
        let bounds = ["enum", "const", "pattern", "x-object"];
        is_text && bounds.iter().all(|bound| schema.get(bound).is_none())
    }
    fn walk(
        schema: &Value,
        place: &str,
        types: &Value,
        seen: &mut BTreeSet<String>,
        tell: &mut impl FnMut(&str),
    ) {
        match schema {
            Value::Object(rules) => {
                if rules.contains_key("x-content") {
                    return;
                }
                if is_free(schema) {
                    tell(place);
                }
                for (word, rule) in rules {
                    match (word.as_str(), rule) {
                        ("$ref", Value::String(target)) => {
                            let name = target.trim_start_matches("#/output_types/");
                            if seen.insert(name.to_owned()) {
                                walk(&types[name], name, types, seen, tell);
                            }
                        }
                        ("properties", Value::Object(fields)) => {
                            let owner = place.split('.').next().unwrap();
                            for (name, field) in fields {
                                walk(field, &format!("{owner}.{name}"), types, seen, tell);
                            }
                        }
                        ("default", _) => {}
                        _ => walk(rule, place, types, seen, tell),
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, place, types, seen, tell);
                }
            }
            _ => {}
        }
    }
    let description = description();
    let mut free = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for (name, query) in description["readings"]["queries"].as_object().unwrap() {
        let types = &description["output_types"];
        walk(&query["output"], name, types, &mut seen, &mut |place| {
            free.insert(place.to_owned());
        });
    }
    let known: BTreeSet<_> = WORDS_OF_THE_PROGRAM
        .iter()
        .map(|own| (*own).to_owned())
        .collect();
    let open: Vec<_> = free.difference(&known).collect();
    let stale: Vec<_> = known.difference(&free).collect();
    assert!(open.is_empty(), "без пометки x-content: {open:?}");
    assert!(stale.is_empty(), "таких строк в ответах нет: {stale:?}");
}

/// Разбор и схема согласны: что приняли типы, то описано схемой, а лишнее поле и чужой тип не проходят ни там, ни там.
#[test]
fn schemas_describe_what_is_really_read() {
    let demo = Demo::new();
    let mut wrong = Vec::new();
    let names = operations::Names::default();
    let knowledge = Knowledge::default();
    let around = operations::wire::Around::new(&demo.project, &names, &knowledge);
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

/// Право на файл называет и сам файл: выдача на одну папку другую не открывает.
#[test]
fn a_right_to_a_file_names_the_file() {
    let files = |op: &str, input: Value| {
        let access = access_of(op, &input).into_iter();
        let files = access.filter(|access| access.right == Right::ReadFiles);
        files.map(|access| access.path).collect::<Vec<_>>()
    };
    let file = |path: &str| {
        let file = json!({ "name": "a", "path": path, "has_video": true, "duration": "1s" });
        json!({ "file": file })
    };
    assert_eq!(
        files("media.add", file("/films/a.mp4")),
        [Some("/films/a.mp4".to_owned())]
    );
    let two = [file("/films/a.mp4"), file("/secret/b.mp4")];
    let two = two.map(|input| json!({ "op": "media.add", "input": input }));
    assert_eq!(
        files("edit.group", json!({ "commands": two })),
        ["/films/a.mp4", "/secret/b.mp4"].map(|path| Some(path.to_owned()))
    );
    let edit = access_of("clip.delete", &json!({ "clips": ["clip:1"] }));
    assert!(edit.iter().all(|access| access.path.is_none()));
}

/// Шаблон везёт запись проекта, а в ней пути. Право нужно на каждый: на материал, на рисунок и на таблицу. Запись без файлов
/// чтения файлов не просит вовсе, кусок монтажа тоже. Настоящий путь встаёт на место присланного.
#[test]
fn a_record_names_the_files_it_brings() {
    let demo = Demo::new();
    let template = |project: &Project| {
        let file = encode(ProjectRecord::excerpt(project)).unwrap();
        let file: Value = serde_json::from_slice(&file).unwrap();
        let mark = json!({ "key": "00000000000000b1", "edition": "0000000000000001" });
        json!({
            "template": { "parcel": { "file": file }, "mark": mark },
            "delivery": { "place": { "at": "0s" } },
        })
    };
    let files = |op: &str, input: &Value| {
        let access = access_of(op, input).into_iter();
        let files = access.filter(|access| access.right == Right::ReadFiles);
        files.map(|access| access.path).collect::<Vec<_>>()
    };
    let paths = |paths: &[&str]| -> Vec<Option<String>> {
        paths.iter().map(|path| Some((*path).to_owned())).collect()
    };

    let empty = template(&Demo::empty());
    assert_eq!(files("template.accept", &empty), paths(&[]));

    let added = |op: &str| {
        let own = Operation::all().find(|own| own.name == op).unwrap();
        demo.example(own)
    };
    let table = command(
        "table.set_file",
        json!({ "table": { "$created": "guests" }, "file": { "path": "/lists/guests.csv", "is_followed": false } }),
    );
    let mut guests = added("table.add");
    guests.created_as = Some("guests".to_owned());
    let commands = [
        added("media.add"),
        added("graphic.add_drawing"),
        guests,
        table,
    ];
    let filled = run(&Demo::empty(), &commands).unwrap().document;
    let all = [
        "/lists/guests.csv",
        "/project/beach.mp4",
        "/project/logo.svg",
    ];
    let mut input = template(&filled);
    assert_eq!(files("template.accept", &input), paths(&all));
    let group = json!({ "commands": [{ "op": "template.accept", "input": input }] });
    assert_eq!(files("edit.group", &group), paths(&all));

    settle_files("template.accept", &mut input, &mut |sent| {
        Some(format!("/real{sent}"))
    });
    let settled = all.map(|path| format!("/real{path}"));
    let settled: Vec<&str> = settled.iter().map(String::as_str).collect();
    assert_eq!(files("template.accept", &input), paths(&settled));

    // Кусок монтажа называет материал номерами из документа: читать ему с диска нечего.
    let tracks = demo.project.tracks().iter();
    let clips: Vec<_> = tracks
        .flat_map(|track| track.clips())
        .map(Clip::id)
        .collect();
    let copied = demo.project.copy_clip_fragment(&clips).unwrap();
    let recorded: Value = serde_json::from_slice(&encode_fragment(&copied).unwrap()).unwrap();
    let pasted = json!({ "fragment": { "recorded": recorded }, "at": "0s" });
    assert_eq!(files("clip.paste", &pasted), paths(&[]));
}

/// Подпись правки — имена её операций: у окна и у клиента они одни и те же.
#[test]
fn an_edit_is_labelled_by_its_operations() {
    let demo = Demo::new();
    for operation in Operation::all() {
        let done = run(&demo.project, &[demo.example(operation)]).unwrap();
        // Группа называется по своим частям: в примере это два переноса клипа.
        let expected = match operation.name {
            "edit.group" => "clip.move",
            own => own,
        };
        assert_eq!(label_of(&done.commands), expected);
    }
    let mark = |at: &str| command("marker.add", json!({ "at": at }));
    let delete = command("clip.delete", json!({ "clips": [demo.roles["clip:5"]] }));
    let done = run(&demo.project, &[mark("1.1s"), mark("1.7s"), delete]).unwrap();
    assert_eq!(label_of(&done.commands), "marker.add, clip.delete");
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
        "instrument" => "InstrumentView",
        "pattern" => "PatternView",
        "note" => "NoteView",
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
