//! Язык целиком: схемы, права, причины и каталоги. Собирается из тех же типов, которыми язык разбирает присланное.
//!
//! Пометки схемы, которых нет в JSON Schema:
//! - `x-object` — имя объекта такого вида;
//! - `x-clock` — чьё это время: монтажа, клипа, файла; `x-unit` — единица числа;
//! - `x-content` — текст, название или путь: без права на них ответ отдаёт [`HIDDEN`];
//! - `x-rights` — права, которых требует присланное значение сверх права править.
mod probe;
pub(crate) mod schemas;

pub use probe::{Aim, Probe, availability, probe};
pub use schemas::{DESCRIPTIVE, UNDERSTOOD};

use crate::{
    commands::{Description, Operation},
    printing::value_of,
    reads::{EffectDescription, Query, QueryDescription, knob_families},
    reasons::{self, Reason},
    report::CONSEQUENCES,
};
use protocol::{Capability, CapabilityKind, HistoryEffect, Receipt, Right};
use schemars::{
    SchemaGenerator,
    generate::{Contract, SchemaSettings},
};
use schemas::{Step, Types, repointed};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

/// Что стоит в ответе на месте скрытого: клиент отличает «имени нет» от «имя не показали».
pub const HIDDEN: &str = "$hidden";

struct Command {
    description: &'static Description,
    summary: String,
    input: Value,
}

struct Reading {
    description: &'static QueryDescription,
    summary: String,
    input: Value,
    /// Схема того, что лежит в `items`.
    output: Value,
}

struct Language {
    commands: BTreeMap<&'static str, Command>,
    readings: BTreeMap<&'static str, Reading>,
    receipt: Value,
    inputs: Types,
    outputs: Types,
}

static LANGUAGE: LazyLock<Language> = LazyLock::new(Language::assembled);

fn generator(contract: Contract) -> SchemaGenerator {
    let settings = SchemaSettings::draft2020_12().with(|settings| settings.contract = contract);
    settings.into_generator()
}

/// Варианты перечисления операций: имя, описание и схема полей.
fn variants(schema: &Value) -> impl Iterator<Item = (&String, &Value, String)> {
    let several = schema.get("oneOf").and_then(Value::as_array);
    let variants = several.map_or_else(|| std::slice::from_ref(schema), Vec::as_slice);
    variants.iter().flat_map(|variant| {
        let about = variant.get("description").and_then(Value::as_str);
        let fields = variant.get("properties").and_then(Value::as_object);
        let fields = fields.into_iter().flatten();
        fields.map(move |(name, input)| (name, input, about.unwrap_or_default().to_owned()))
    })
}

impl Language {
    fn assembled() -> Self {
        let mut inputs = generator(Contract::Deserialize);
        let mut outputs = generator(Contract::Serialize);
        let areas: Vec<Value> = Operation::schemas(&mut inputs)
            .into_iter()
            .map(Value::from)
            .collect();
        let mut summaries: BTreeMap<&str, (&Value, String)> = areas
            .iter()
            .flat_map(variants)
            .map(|(name, input, about)| (name.as_str(), (input, about)))
            .collect();
        let commands = Operation::all().filter_map(|description| {
            let (input, summary) = summaries.remove(description.name)?;
            let command = Command {
                description,
                summary,
                input: input.clone(),
            };
            Some((description.name, command))
        });
        let commands = commands.collect();
        let queries = <Query as schemars::JsonSchema>::json_schema(&mut inputs);
        let queries = Value::from(queries);
        let mut summaries: BTreeMap<&str, (&Value, String)> = variants(&queries)
            .map(|(name, input, about)| (name.as_str(), (input, about)))
            .collect();
        let readings = Query::LIST.iter().filter_map(|description| {
            let (input, summary) = summaries.remove(description.name)?;
            let reading = Reading {
                description,
                summary,
                input: input.clone(),
                output: Value::from((description.output)(&mut outputs)),
            };
            Some((description.name, reading))
        });
        let readings = readings.collect();
        let receipt = Value::from(outputs.subschema_for::<Receipt>());
        let types = |mut generator: SchemaGenerator| Types(generator.take_definitions(true));
        Self {
            commands,
            readings,
            receipt,
            inputs: types(inputs),
            outputs: types(outputs),
        }
    }
}

/// Права, без которых операцию не начать. Чей вариант правят и хватает ли прав, решает ядро.
const EDITING: &[Right] = &[Right::EditOwnVariant];
const READING: &[Right] = &[Right::ReadProject];

/// Все команды и чтения языка вместе с самостоятельными схемами.
pub fn capabilities() -> Vec<Capability> {
    let language = &*LANGUAGE;
    let commands = language.commands.values().map(|command| Capability {
        id: command.description.name.to_owned(),
        kind: CapabilityKind::Command,
        summary: command.summary.clone(),
        input: language.inputs.standalone(&command.input),
        output: language.outputs.standalone(&language.receipt),
        rights: EDITING.to_vec(),
        history: HistoryEffect::OneStep,
        can_cancel: false,
        refusals: owned(command.description.refusals),
    });
    let readings = language.readings.values().map(|reading| Capability {
        id: reading.description.name.to_owned(),
        kind: CapabilityKind::Query,
        summary: reading.summary.clone(),
        input: language.inputs.standalone(&reading.input),
        output: language.outputs.standalone(&reading.output),
        rights: READING.to_vec(),
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: owned(reading.description.refusals),
    });
    commands.chain(readings).collect()
}

fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// Права, которых требует именно этот вход: файл с диска, чужой шейдер. Незнакомая операция не требует ничего: её
/// назовёт разбор.
pub fn rights_of(operation: &str, input: &Value) -> BTreeSet<Right> {
    let Some(command) = LANGUAGE.commands.get(operation) else {
        let reading = LANGUAGE.readings.contains_key(operation);
        return READING.iter().copied().filter(|_| reading).collect();
    };
    let mut rights: BTreeSet<Right> = EDITING.iter().copied().collect();
    let mut visited = input.clone();
    LANGUAGE
        .inputs
        .walk(&command.input, &mut visited, &mut |rules, value| {
            if let Some(needed) = rules.get("x-rights").filter(|_| !value.is_null()) {
                // Имена прав в пометках сверены тестом с их перечислением.
                let needed = serde_json::from_value::<Vec<Right>>(needed.clone());
                rights.extend(needed.unwrap_or_default());
            }
            Step::Inside
        });
    // В группе лежат другие операции: у каждой свои права.
    let nested = input.get("commands").and_then(Value::as_array);
    for nested in nested.into_iter().flatten() {
        let name = nested.get("op").and_then(Value::as_str);
        if let Some((name, input)) = name.zip(nested.get("input")) {
            rights.extend(rights_of(name, input));
        }
    }
    rights
}

/// Убирает из ответа тексты, названия и пути. Отсекает по схеме, а не поиском по словам.
pub fn hide_content(query: &str, items: &mut Value) {
    let Some(reading) = LANGUAGE.readings.get(query) else {
        return;
    };
    let mut hide = |rules: &Map<String, Value>, value: &mut Value| {
        if rules.contains_key("x-content") && !value.is_null() {
            *value = json!({ HIDDEN: Right::ReadContent });
            return Step::Past;
        }
        Step::Inside
    };
    let types = &LANGUAGE.outputs;
    match items {
        Value::Array(items) if reading.description.is_paged => {
            for item in items {
                types.walk(&reading.output, item, &mut hide);
            }
        }
        item => {
            types.walk(&reading.output, item, &mut hide);
        }
    }
}

/// Подходит ли присланное под схему операции или чтения. Разбирают его типы, и ответ у них один: это сверяет тест.
pub fn fits_input(name: &str, input: &Value) -> bool {
    let language = &*LANGUAGE;
    let command = language.commands.get(name).map(|own| &own.input);
    let schema = command.or_else(|| language.readings.get(name).map(|own| &own.input));
    schema.is_some_and(|schema| language.inputs.fits(schema, input))
}

/// Подходит ли ответ чтения под его схему.
pub fn fits_output(query: &str, items: &Value) -> bool {
    let types = &LANGUAGE.outputs;
    let Some(reading) = LANGUAGE.readings.get(query) else {
        return false;
    };
    match items {
        Value::Array(items) if reading.description.is_paged => {
            items.iter().all(|item| types.fits(&reading.output, item))
        }
        item => types.fits(&reading.output, item),
    }
}

const INPUT_TYPES: &str = "#/input_types/";
const OUTPUT_TYPES: &str = "#/output_types/";

/// Язык одним файлом: он лежит в репозитории, и перемена языка видна в нём как разница.
pub fn description() -> Value {
    let language = &*LANGUAGE;
    let commands = language.commands.iter().map(|(name, command)| {
        let creates = command.description.creates.iter();
        let creates: Vec<_> = creates.map(|kind| kind.word()).collect();
        let about = json!({
            "summary": command.summary,
            "input": repointed(&command.input, INPUT_TYPES),
            "creates": creates,
            "refusals": command.description.refusals,
            "example": (command.description.example)(),
        });
        ((*name).to_owned(), about)
    });
    let readings = language.readings.iter().map(|(name, reading)| {
        let about = json!({
            "summary": reading.summary,
            "input": repointed(&reading.input, INPUT_TYPES),
            "output": repointed(&reading.output, OUTPUT_TYPES),
            "is_paged": reading.description.is_paged,
            "refusals": reading.description.refusals,
            "example": (reading.description.example)(),
        });
        ((*name).to_owned(), about)
    });
    let types = |types: &Types, place: &str| {
        let types = types.0.iter();
        let types = types.map(|(name, schema)| (name.clone(), repointed(schema, place)));
        Value::Object(types.collect())
    };
    let named = |reasons: &[Reason]| {
        let reasons = reasons.iter();
        let reasons = reasons.map(|own| (own.name.to_owned(), own.meaning.into()));
        Value::Object(reasons.collect())
    };
    let effects = effect_catalog::built_in::effects().iter();
    let effects: Vec<_> = effects
        .map(|effect| {
            let mut about = value_of(&EffectDescription::of(effect));
            // Отпечаток меняется с каждой правкой шейдера, а язык от неё прежний.
            about.as_object_mut().map(|about| about.remove("print"));
            about
        })
        .collect();
    sorted(&json!({
        "about": "Язык правок и чтений проекта. Файл собран командой `cargo xtask language --write`, руками его не правят.",
        "commands": {
            "rights": EDITING,
            "history": HistoryEffect::OneStep,
            "output": repointed(&language.receipt, OUTPUT_TYPES),
            "common_refusals": COMMON_REFUSALS,
            "operations": Value::Object(commands.collect()),
        },
        "readings": {
            "rights": READING,
            "history": HistoryEffect::None,
            "common_refusals": COMMON_READING_REFUSALS,
            "queries": Value::Object(readings.collect()),
        },
        "reasons": named(reasons::ALL),
        "consequences": named(CONSEQUENCES),
        "input_types": types(&language.inputs, INPUT_TYPES),
        "output_types": types(&language.outputs, OUTPUT_TYPES),
        "knobs": value_of(&knob_families()),
        "effects": effects,
    }))
}

/// Причины, которые возможны у любой операции: разбор входа, место правки, ожидание расчёта. В списке самой операции их
/// нет.
pub const COMMON_REFUSALS: &[&str] = &[
    reasons::VALUE_UNREADABLE,
    reasons::VALUE_WRONG_TYPE,
    reasons::VALUE_OUT_OF_RANGE,
    reasons::VALUE_WRONG_LENGTH,
    reasons::VALUE_UNKNOWN_NAME,
    reasons::VALUE_NOT_FINITE,
    reasons::FIELD_UNKNOWN,
    reasons::FIELD_MISSING,
    reasons::OBJECT_UNREADABLE,
    reasons::OBJECT_WRONG_KIND,
    reasons::CREATED_UNKNOWN,
    reasons::CREATED_NOT_THERE,
    reasons::CREATED_NAME_TAKEN,
    reasons::SEQUENCE_GONE,
    reasons::LOOK_GONE,
    reasons::FORMAT_GONE,
    reasons::ANSWER_NOT_READY,
];

/// Самая длинная запись, которую ещё кладут в одну строку. Это вид файла, а не настройка человека: от него зависит,
/// насколько мелко видна разница.
const LINE: usize = 110;

/// Описание языка текстом: короткое — одной строкой, длинное — по полям.
pub fn description_text() -> String {
    let mut text = String::new();
    print_into(&description(), 0, &mut text);
    text.push('\n');
    text
}

fn print_into(value: &Value, depth: usize, text: &mut String) {
    let short = value.to_string();
    let inner = "  ".repeat(depth + 1);
    let outer = "  ".repeat(depth);
    match value {
        _ if short.chars().count() + outer.len() <= LINE => text.push_str(&short),
        Value::Object(fields) => {
            text.push('{');
            for (index, (name, field)) in fields.iter().enumerate() {
                let comma = if index == 0 { "" } else { "," };
                text.push_str(&format!("{comma}\n{inner}{}: ", Value::from(name.as_str())));
                print_into(field, depth + 1, text);
            }
            text.push_str(&format!("\n{outer}}}"));
        }
        Value::Array(items) => {
            text.push('[');
            for (index, item) in items.iter().enumerate() {
                let comma = if index == 0 { "" } else { "," };
                text.push_str(&format!("{comma}\n{inner}"));
                print_into(item, depth + 1, text);
            }
            text.push_str(&format!("\n{outer}]"));
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            text.push_str(&short);
        }
    }
}

/// Причины, возможные у любого чтения.
pub const COMMON_READING_REFUSALS: &[&str] = &[
    reasons::READING_UNKNOWN,
    reasons::PAGE_BROKEN,
    reasons::VALUE_UNREADABLE,
    reasons::VALUE_WRONG_TYPE,
    reasons::VALUE_OUT_OF_RANGE,
    reasons::VALUE_UNKNOWN_NAME,
    reasons::FIELD_UNKNOWN,
    reasons::FIELD_MISSING,
    reasons::OBJECT_UNREADABLE,
    reasons::OBJECT_WRONG_KIND,
    reasons::CREATED_UNKNOWN,
    reasons::SEQUENCE_GONE,
    reasons::LOOK_GONE,
    reasons::FORMAT_GONE,
];

/// Поля по алфавиту. Хранит ли таблица JSON порядок вставки, решают соседние крейты сборки, а файл обязан выходить один
/// и тот же.
fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(fields) => {
            let fields: BTreeMap<_, _> = fields.iter().collect();
            let fields = fields.into_iter();
            Value::Object(
                fields
                    .map(|(name, field)| (name.clone(), sorted(field)))
                    .collect(),
            )
        }
        Value::Array(items) => items.iter().map(sorted).collect(),
        plain => plain.clone(),
    }
}
