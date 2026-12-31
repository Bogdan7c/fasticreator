//! Язык целиком: схемы, права, причины и каталоги. Собирается из тех же типов, которыми язык разбирает присланное.
//! Пометки, которых нет в JSON Schema, перечислены и объяснены в [`marks`].
mod marks;
mod probe;
mod record_files;
pub(crate) mod schemas;

pub use probe::{Aim, Probe, availability, probe};
pub use schemas::{DESCRIPTIVE, UNDERSTOOD};

use crate::{
    commands::{Description, Operation},
    printing::value_of,
    reads::{
        EffectDescription, InstrumentDescription, Query, QueryDescription, absence_of,
        knob_families,
    },
    reasons::{self, Reason},
    report::CONSEQUENCES,
};
use document::model::{project::Rule, settings::ProjectSettings};
use protocol::{
    ActsOn, Capability, CapabilityKind, HistoryEffect, ObjectId, ObjectKind, Receipt, Right,
};
use record_files::each_record_file;
use schemars::{
    JsonSchema, SchemaGenerator,
    generate::{Contract, SchemaSettings},
};
use schemas::{OWN_TYPES, Step, Types, repointed};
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

/// Именованные типы направления. Умолчания называют уже собранным типам: пусто ли поле, видно по тому, на что оно
/// ссылается.
fn types(mut generator: SchemaGenerator) -> Types {
    let bare = Types(generator.take_definitions(true));
    let mut named = bare.clone();
    let schemas = named.0.values_mut();
    schemas.for_each(|schema| bare.name_defaults(schema));
    named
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
        let inputs = types(inputs);
        let mut outputs = types(outputs);
        // Отказывают во входе: у ответа причин не бывает.
        for schema in outputs.0.values_mut() {
            schemas::forget(schema, REFUSALS);
        }
        let mut language = Self {
            commands,
            readings,
            receipt,
            inputs,
            outputs,
        };
        let commands = language.commands.values_mut().map(|own| &mut own.input);
        let readings = language.readings.values_mut().map(|own| &mut own.input);
        for input in commands.chain(readings) {
            language.inputs.name_defaults(input);
        }
        language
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
        rights_by_input: language.rights_by_input(&command.input),
        acts_on: ActsOn::OneVariant,
        history: HistoryEffect::OneStep,
        can_cancel: false,
        refusals: refusals_of(command.description.name).into_iter().collect(),
    });
    let readings = language.readings.values().map(|reading| Capability {
        id: reading.description.name.to_owned(),
        kind: CapabilityKind::Query,
        summary: reading.summary.clone(),
        input: language.inputs.standalone(&reading.input),
        output: language.outputs.standalone(&reading.output),
        rights: READING.to_vec(),
        rights_by_input: Vec::new(),
        acts_on: ActsOn::OneVariant,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: refusals_of(reading.description.name).into_iter().collect(),
    });
    commands.chain(readings).collect()
}

impl Language {
    /// Права, которых может потребовать вход команды сверх права на правку: по пометкам его схемы, тем же, что читает
    /// [`access_of`]. Группа несёт чужие команды, поэтому ей может понадобиться всё, что нужно любой из них.
    fn rights_by_input(&self, input: &Value) -> Vec<Right> {
        let is_group = input.pointer("/properties/commands").is_some();
        let of_all = self.commands.values().map(|command| &command.input);
        let inputs: Vec<&Value> = if is_group {
            of_all.collect()
        } else {
            vec![input]
        };
        let mut all = BTreeSet::new();
        for input in inputs {
            self.inputs.gather_marks(input, &mut |rules| {
                if let Some(own) = rules.get("x-rights") {
                    // Имена прав в пометках сверены тестом с их перечислением.
                    let own = serde_json::from_value::<Vec<Right>>(own.clone());
                    all.extend(own.unwrap_or_default());
                }
            });
        }
        all.into_iter().collect()
    }

    /// Причины операции или чтения: её собственные и те, что несут типы её полей. Клип, которого нет, или незнакомую
    /// ручку могут прислать в любом поле такого типа, поэтому руками их не перечисляют.
    fn refusals(&self, own: &[&str], input: &Value, common: &[&str]) -> BTreeSet<String> {
        let mut all: BTreeSet<String> = own.iter().map(|name| (*name).to_owned()).collect();
        self.inputs.gather_marks(input, &mut |rules| {
            let named = rules.get(REFUSALS).and_then(Value::as_array);
            let named = named.into_iter().flatten().filter_map(Value::as_str);
            all.extend(named.map(str::to_owned));
            let object = rules.get("x-object").and_then(Value::as_str);
            let kinds = ObjectKind::ALL.iter();
            let kind = kinds.copied().find(|kind| Some(kind.word()) == object);
            all.extend(kind.map(|kind| absence_of(kind).to_owned()));
        });
        all.retain(|name| !common.contains(&name.as_str()));
        all
    }

    fn refusals_of_command(&self, command: &Command) -> BTreeSet<String> {
        self.refusals(
            command.description.refusals,
            &command.input,
            COMMON_REFUSALS,
        )
    }

    /// Лежат ли во входе другие операции.
    fn holds_operations(&self, input: &Value) -> bool {
        let mut holds = false;
        self.inputs.gather_marks(input, &mut |rules| {
            holds |= rules.contains_key("x-operation");
        });
        holds
    }
}

/// Причины отказа операции или чтения, кроме общих для всех. Незнакомое имя причин не называет.
pub fn refusals_of(name: &str) -> BTreeSet<String> {
    let language = &*LANGUAGE;
    if let Some(command) = language.commands.get(name) {
        let mut all = language.refusals_of_command(command);
        if language.holds_operations(&command.input) {
            // Вложенная команда откажет так же, как отказала бы сама.
            let every = language.commands.values();
            all.extend(every.flat_map(|other| language.refusals_of_command(other)));
        }
        return all;
    }
    let reading = language.readings.get(name);
    reading.map_or_else(BTreeSet::new, |reading| {
        let own = reading.description.refusals;
        language.refusals(own, &reading.input, COMMON_READING_REFUSALS)
    })
}

/// Пометка типа: причины, которые даёт его разбор.
const REFUSALS: &str = "x-refusals";

/// Право, которого требует вход, и файл, на который оно нужно.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Access {
    pub right: Right,
    /// Путь, как его прислали. `None` — право нужно не на файл.
    pub path: Option<String>,
}

impl From<Right> for Access {
    fn from(right: Right) -> Self {
        Self { right, path: None }
    }
}

/// Права, которых требует именно этот вход: файл с диска, чужой шейдер. Незнакомая операция не требует ничего: её
/// назовёт разбор.
pub fn rights_of(operation: &str, input: &Value) -> BTreeSet<Right> {
    let access = access_of(operation, input).into_iter();
    access.map(|access| access.right).collect()
}

/// То же вместе с файлами: выдача на одну папку не открывает другую.
pub fn access_of(operation: &str, input: &Value) -> BTreeSet<Access> {
    let mut needed = BTreeSet::new();
    each_access(operation, &mut input.clone(), &mut |right, value| {
        needed.insert(Access {
            right,
            path: value.map(|path| path.clone()),
        });
    });
    needed
}

/// Ставит вместо присланных путей настоящие. В документ обязан лечь тот путь, на который дали право: по присланному позже
/// открыли бы файл, куда ссылка ведёт к тому времени. `real` отвечает, куда ведёт присланный; `None` — оставить как есть.
pub fn settle_files(
    operation: &str,
    input: &mut Value,
    real: &mut dyn FnMut(&str) -> Option<String>,
) {
    each_access(operation, input, &mut |_, sent| {
        if let Some(sent) = sent
            && let Some(settled) = real(sent)
        {
            *sent = settled;
        }
    });
}

/// Обходит вход и называет каждое право, которого тот требует, вместе с путём, если право нужно на файл.
fn each_access(
    operation: &str,
    input: &mut Value,
    visit: &mut dyn FnMut(Right, Option<&mut String>),
) {
    let Some(command) = LANGUAGE.commands.get(operation) else {
        if LANGUAGE.readings.contains_key(operation) {
            READING.iter().for_each(|right| visit(*right, None));
        }
        return;
    };
    EDITING.iter().for_each(|right| visit(*right, None));
    LANGUAGE
        .inputs
        .walk(&command.input, input, &mut |rules, value| {
            if let Some(own) = rules.get("x-rights").filter(|_| !value.is_null()) {
                // Имена прав в пометках сверены тестом с их перечислением.
                let own = serde_json::from_value::<Vec<Right>>(own.clone());
                for right in own.unwrap_or_default() {
                    match value {
                        Value::String(path) if right == Right::ReadFiles => {
                            visit(right, Some(path));
                        }
                        // Объект с такой пометкой — запись проекта: свои файлы она называет сама.
                        Value::Object(_) if right == Right::ReadFiles => {
                            each_record_file(value, &mut |path| visit(right, Some(path)));
                        }
                        _ => visit(right, None),
                    }
                }
            }
            Step::Inside
        });
    // В группе лежат другие операции: у каждой свои права.
    let nested = input.get_mut("commands").and_then(Value::as_array_mut);
    for nested in nested.into_iter().flatten() {
        let name = nested.get("op").and_then(Value::as_str).map(str::to_owned);
        if let Some((name, input)) = name.zip(nested.get_mut("input")) {
            each_access(&name, input, visit);
        }
    }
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

/// Меняет имена объектов в ответе чтения. Где имена, говорит схема, а не вид строки.
pub(crate) fn rename_in_answer(
    query: &str,
    items: &mut Value,
    rename: &mut dyn FnMut(ObjectId) -> ObjectId,
) {
    if let Some(reading) = LANGUAGE.readings.get(query) {
        let types = &LANGUAGE.outputs;
        let mut visit = renaming(rename);
        match items {
            Value::Array(items) if reading.description.is_paged => {
                for item in items {
                    types.walk(&reading.output, item, &mut visit);
                }
            }
            item => {
                types.walk(&reading.output, item, &mut visit);
            }
        }
    }
}

/// То же во входе чтения.
pub(crate) fn rename_in_input(
    query: &str,
    input: &mut Value,
    rename: &mut dyn FnMut(ObjectId) -> ObjectId,
) {
    if let Some(reading) = LANGUAGE.readings.get(query) {
        let types = &LANGUAGE.inputs;
        types.walk(&reading.input, input, &mut renaming(rename));
    }
}

fn renaming(
    rename: &mut dyn FnMut(ObjectId) -> ObjectId,
) -> impl FnMut(&Map<String, Value>, &mut Value) -> Step {
    let any_object = format!("{OWN_TYPES}{}", <ObjectId as JsonSchema>::schema_name());
    move |rules, value| {
        let target = rules.get("$ref").and_then(Value::as_str);
        if target != Some(any_object.as_str()) && !rules.contains_key("x-object") {
            return Step::Inside;
        }
        if let Value::String(text) = value
            && let Ok(object) = text.parse()
        {
            *text = rename(object).to_string();
        }
        Step::Past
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
            "refusals": refusals_of(name),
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
            "refusals": refusals_of(name),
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
    let effects = effects.chain(document::model::sound_nodes::effects());
    let effects: Vec<_> = effects
        .map(|effect| {
            let mut about = value_of(&EffectDescription::of(effect));
            // Отпечаток меняется с каждой правкой шейдера, а язык от неё прежний.
            about.as_object_mut().map(|about| about.remove("print"));
            about
        })
        .collect();
    let instruments = document::model::sound_nodes::offered_instruments();
    let instruments: Vec<_> = instruments
        .map(|node| value_of(&InstrumentDescription::of(node)))
        .collect();
    json!({
        "about": "Язык правок и чтений проекта. Файл собран командой `cargo xtask language --write`, руками его не правят. \
                  Поле, которого нет среди required, можно не называть: чего ждать, сказано в его default. В ответе \
                  пропущенное поле значит то же, а поле без default — что у объекта этого нет.",
        "commands": {
            "rights": EDITING,
            "history": HistoryEffect::OneStep,
            "output": repointed(&language.receipt, OUTPUT_TYPES),
            "common_refusals": COMMON_REFUSALS,
            "document_rules": document_rules(),
            "operations": Value::Object(commands.collect()),
        },
        "readings": {
            "rights": READING,
            "history": HistoryEffect::None,
            "common_refusals": COMMON_READING_REFUSALS,
            "queries": Value::Object(readings.collect()),
        },
        "marks": named(marks::MARKS),
        "reasons": named(reasons::ALL),
        "consequences": named(CONSEQUENCES),
        "input_types": types(&language.inputs, INPUT_TYPES),
        "output_types": types(&language.outputs, OUTPUT_TYPES),
        // Сам язык от проекта не зависит: начальные значения здесь для кадра, который у нового проекта.
        "knobs": value_of(&knob_families(ProjectSettings::default().frame_size())),
        "effects": effects,
        "instruments": instruments,
    })
}

/// Чем отказывают итогу пакета, когда каждая его команда прошла: правила самого документа.
pub fn document_rules() -> Vec<&'static str> {
    Rule::ALL.iter().map(|rule| rule.code()).collect()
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
    reasons::FIELD_NOT_HERE,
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

/// Описание языка текстом.
pub fn description_text() -> String {
    printed(&description())
}

/// Описание так, как оно лежит в репозитории: поля по алфавиту, короткое — одной строкой, длинное — по полям.
pub fn printed(description: &Value) -> String {
    let mut text = String::new();
    print_into(&sorted(description), 0, &mut text);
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
