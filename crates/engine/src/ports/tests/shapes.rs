//! Настоящий ответ против описания: то, что порт обещает в `docs/core/program.json`, он и отвечает. Стол проверок портов
//! пропускает через эту сверку каждый прочитанный ответ и каждое исполненное действие, поэтому своих вызовов ей не нужно.
use super::*;

/// Падает, если в ответе есть неописанное поле или нет обязательного. Места, о которых описание молчит, не судит.
pub(super) fn assert_told_as_described(schema: &Value, told: &Value, at: &str) {
    if let Err(complaint) = judge(schema, schema, told, at) {
        panic!("{complaint}");
    }
}

/// Один вариант того, каким может быть объект: размеченное перечисление описывают списком таких вариантов.
#[derive(Clone, Default)]
struct Shape<'a> {
    fields: Vec<(&'a str, &'a Value)>,
    required: Vec<&'a str>,
    /// Разрешены ли поля сверх названных.
    is_open: bool,
}

/// Разворачивает ссылки и «одно из» в плоские варианты объекта.
fn shapes<'a>(root: &'a Value, schema: &'a Value) -> Vec<Shape<'a>> {
    if let Some(path) = schema["$ref"].as_str() {
        let target = root.pointer(path.trim_start_matches('#'));
        return shapes(root, target.unwrap_or_else(|| panic!("нет {path}")));
    }
    let mut own = Shape::default();
    for (name, part) in schema["properties"].as_object().into_iter().flatten() {
        own.fields.push((name, part));
    }
    let required = schema["required"].as_array().into_iter().flatten();
    own.required = required.filter_map(Value::as_str).collect();
    let others = schema.get("additionalProperties");
    own.is_open = !matches!(others, None | Some(Value::Bool(false)));
    let mut all = vec![own];
    // Из «всё сразу» берут каждую часть, из «одно из» — по одной в свой вариант.
    for part in schema["allOf"].as_array().into_iter().flatten() {
        all = joined(all, shapes(root, part));
    }
    for keyword in ["oneOf", "anyOf"] {
        if let Some(choices) = schema[keyword].as_array() {
            let real = choices.iter().filter(|choice| choice["type"] != "null");
            let each = real.flat_map(|choice| shapes(root, choice)).collect();
            all = joined(all, each);
        }
    }
    all
}

/// Каждый вариант слева с каждым вариантом справа.
fn joined<'a>(left: Vec<Shape<'a>>, right: Vec<Shape<'a>>) -> Vec<Shape<'a>> {
    if right.is_empty() {
        return left;
    }
    let pairs = left.iter().flat_map(|one| {
        right.iter().map(move |other| {
            let mut both = one.clone();
            both.fields.extend(other.fields.iter().copied());
            both.required.extend(other.required.iter().copied());
            both.is_open |= other.is_open;
            both
        })
    });
    pairs.collect()
}

/// Список, каким он описан сам по себе или среди вариантов «список или null».
fn items_of<'a>(root: &'a Value, schema: &'a Value) -> Option<&'a Value> {
    if let Some(path) = schema["$ref"].as_str() {
        return items_of(root, root.pointer(path.trim_start_matches('#'))?);
    }
    let choices = schema["anyOf"].as_array().into_iter().flatten();
    let nested = choices.filter_map(|choice| items_of(root, choice)).next();
    schema.get("items").or(nested)
}

fn judge(root: &Value, schema: &Value, told: &Value, at: &str) -> Result<(), String> {
    if let Some(rows) = told.as_array() {
        let Some(row) = items_of(root, schema) else {
            return Ok(());
        };
        let mut rows = rows.iter().enumerate();
        return rows
            .try_for_each(|(number, one)| judge(root, row, one, &format!("{at}[{number}]")));
    }
    let Some(fields) = told.as_object() else {
        return Ok(());
    };
    let mut complaint = None;
    for shape in shapes(root, schema) {
        match fits(root, &shape, fields, at) {
            Ok(()) => return Ok(()),
            // Жалобу берут от варианта, до которого дело дошло дальше всего: у чужого она о метке варианта.
            Err((depth, text)) => {
                if complaint.as_ref().is_none_or(|(best, _)| depth > *best) {
                    complaint = Some((depth, text));
                }
            }
        }
    }
    complaint.map_or(Ok(()), |(_, text)| Err(text))
}

/// Подходит ли объект под этот вариант. В отказе — сколько проверок он прошёл и что не так.
fn fits(
    root: &Value,
    shape: &Shape<'_>,
    fields: &serde_json::Map<String, Value>,
    at: &str,
) -> Result<(), (usize, String)> {
    // Описание без единого поля молчит об объекте: судить не по чему.
    if shape.fields.is_empty() && shape.required.is_empty() {
        return Ok(());
    }
    let mut passed = 0;
    for (name, part) in &shape.fields {
        let is_other = part
            .get("const")
            .is_some_and(|own| fields.get(*name).is_some_and(|told| told != own));
        if is_other {
            return Err((0, format!("{at}.{name}: другое значение метки")));
        }
    }
    for name in &shape.required {
        if !fields.contains_key(*name) {
            let told = Value::Object(fields.clone());
            return Err((
                passed,
                format!("{at}: описанного поля {name} нет в ответе: {told}"),
            ));
        }
        passed += 1;
    }
    for (name, value) in fields {
        let mut parts = shape
            .fields
            .iter()
            .filter(|(own, _)| own == name)
            .peekable();
        if parts.peek().is_none() {
            if shape.is_open {
                continue;
            }
            return Err((passed, format!("{at}: поля {name} нет в описании")));
        }
        for (_, part) in parts {
            judge(root, part, value, &format!("{at}.{name}")).map_err(|text| (passed, text))?;
        }
        passed += 1;
    }
    Ok(())
}

/// Сама сверка ловит и лишнее, и пропавшее — на любой глубине.
#[test]
fn a_missing_or_undescribed_field_is_noticed() {
    let schema = json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": { "id": {}, "size": { "anyOf": [
                { "type": "object", "properties": { "bytes": {} }, "required": ["bytes"] },
                { "type": "null" },
            ] } },
            "required": ["id"],
        },
    });
    let holds = |told: Value| {
        std::panic::catch_unwind(|| assert_told_as_described(&schema, &told, "ответ")).is_ok()
    };
    assert!(holds(json!([{ "id": 1 }, { "id": 2, "size": null }])));
    assert!(holds(json!([{ "id": 1, "size": { "bytes": 2 } }])));
    assert!(!holds(json!([{ "size": null }])), "нет обязательного");
    assert!(!holds(json!([{ "id": 1, "name": "x" }])), "лишнее");
    assert!(!holds(json!([{ "id": 1, "size": {} }])), "нет вложенного");
}

/// Размеченное перечисление рядом с общими полями: каждый вариант судят по своим.
#[test]
fn every_variant_of_a_tagged_choice_is_judged_by_its_own_fields() {
    let schema = json!({
        "$defs": { "Id": { "type": "string" } },
        "type": "object",
        "properties": { "id": { "$ref": "#/$defs/Id" } },
        "required": ["id"],
        "oneOf": [
            { "properties": { "state": { "const": "queued" }, "ahead": {} }, "required": ["state"] },
            { "properties": { "state": { "const": "done" }, "bytes": {} }, "required": ["state", "bytes"] },
        ],
    });
    let holds = |told: Value| {
        std::panic::catch_unwind(|| assert_told_as_described(&schema, &told, "ответ")).is_ok()
    };
    assert!(holds(json!({ "id": "a", "state": "queued", "ahead": 1 })));
    assert!(holds(json!({ "id": "a", "state": "done", "bytes": 2 })));
    assert!(
        !holds(json!({ "id": "a", "state": "done" })),
        "нет поля варианта"
    );
    assert!(
        !holds(json!({ "id": "a", "state": "queued", "bytes": 2 })),
        "поле чужого варианта"
    );
}
