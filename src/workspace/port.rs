//! Настройки для чужих программ: описание, чтение, смена и возврат к исходным. Это порт ядра: права на сами чтения и действия
//! оно проверило, а здесь решают то, чего общее право не скажет, — закрыта ли именно эта настройка и пускают ли клиента к пути,
//! который в ней лежит.
//!
//! Отказ называет имя и причину, но не значение: ни прежнего, ни присланного.
use super::{
    home::{Changed, NotSet, Seen, SettingsHome, Wanted},
    registry::{self, Setting},
    storage,
    store::WorkspaceError,
};
use crate::preferences::{
    described::{Audience, PlaceUse},
    tree::tree_of,
};
use kernel::{Acted, Actions, Asked, Cause, Reading, ReadingAsked, Readings, reasons};
use operations::Access;
use protocol::{
    ActsOn, Capability, CapabilityKind, ClientId, HistoryEffect, Refusal, RefusalCode, Right, Value,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, json};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const LIST: &str = "settings.list";
const GET: &str = "settings.get";
const SET: &str = "settings.set";
const RESET: &str = "settings.reset";

/// Порт настроек. Ядру он даёт и чтения, и действия.
pub struct SettingsPort {
    home: SettingsHome,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct GetInput {
    /// Без имён отдают всё, что клиенту открыто.
    names: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetInput {
    values: Map<String, Value>,
    expected: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResetInput {
    names: Vec<String>,
    expected: Option<u64>,
}

/// Чего просят: значения уже примерены к своим настройкам.
struct Wish {
    wanted: Wanted,
    values: Vec<(&'static Setting, Value)>,
    expected: Option<u64>,
}

impl SettingsPort {
    pub fn new(home: SettingsHome) -> Self {
        Self { home }
    }

    /// Пускают ли клиента ко всем путям, которые лежат в этом значении. Нет ни одного — и скрывать нечего.
    fn may_see(&self, client: ClientId, right: Right, value: &Value) -> bool {
        let host = self.home.host();
        paths_in(value).into_iter().all(|path| {
            let path = Some(path.to_owned());
            let host = host.as_ref();
            host.is_some_and(|host| host.lets(client, Access { right, path }))
        })
    }

    fn list_page(&self, asked: &ReadingAsked<'_>) -> Reading {
        let after = asked.page.and_then(|page| page.after.as_deref());
        let most = asked.page.map_or(usize::MAX, |page| page.most as usize);
        let all = registry::settings();
        let from = after.map_or(0, |after| {
            let known = all.iter().position(|own| own.name == after);
            known.map_or(all.len(), |place| place + 1)
        });
        let rest = &all[from..];
        let told = &rest[..rest.len().min(most)];
        let last = told.last().map(|own| own.name.clone());
        Reading {
            items: told.iter().map(described).collect(),
            next: last.filter(|_| told.len() < rest.len()),
        }
    }

    fn values(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let input: GetInput = read(asked.input)?;
        let wanted = match &input.names {
            Some(names) => named(names)?,
            None => {
                let open = registry::settings().iter().filter(|own| !own.is_closed());
                open.collect()
            }
        };
        let Seen {
            settings,
            version,
            trouble,
        } = self.home.seen();
        let tree = tree_of(&*settings);
        let mut values = Map::new();
        let mut hidden = Vec::new();
        for setting in wanted {
            let value = setting.value_in(&tree);
            let is_seen =
                file_right(setting).is_none_or(|right| self.may_see(asked.client, right, value));
            if is_seen {
                values.insert(setting.name.clone(), value.clone());
            } else {
                hidden.push(setting.name.as_str());
            }
        }
        let mut items = json!({ "version": version, "values": values });
        if !hidden.is_empty() {
            items["hidden"] = json!(hidden);
        }
        tell_trouble(&mut items, trouble.as_ref());
        Ok(Reading { items, next: None })
    }

    fn change(&self, asked: &Asked, wish: Wish) -> Result<Acted, Refusal> {
        let now = self.home.now();
        let now = tree_of(&*now);
        let mut values = Vec::new();
        for (setting, value) in wish.values {
            let Some(right) = file_right(setting) else {
                values.push((setting, value));
                continue;
            };
            // Не видит, что там лежит, — значит, и затереть это не вправе. Владельца здесь не спрашивают: вопрос назвал бы путь.
            if !self.may_see(asked.client, right, setting.value_in(&now)) {
                let refusal =
                    Refusal::new(RefusalCode::Forbidden).because(reasons::OUTSIDE_FOLDERS);
                return Err(Refusal {
                    missing_right: Some(right),
                    ..refusal.in_field(field_of(setting))
                });
            }
            values.push((setting, settled(setting, &value, asked)?));
        }
        let cause = Cause::operation(asked.client, asked.operation.clone());
        let changed = self.home.set(cause, wish.expected, wish.wanted, &values);
        let Changed {
            version,
            names,
            trouble,
        } = changed.map_err(not_set)?;
        let mut told = json!({ "version": version, "changed": names });
        tell_trouble(&mut told, trouble.as_ref());
        Ok(Acted::Done(told))
    }
}

impl Readings for SettingsPort {
    fn list(&self) -> Vec<Capability> {
        vec![
            reading(
                LIST,
                "Какие у программы настройки: имя, что она значит, каким бывает значение, пределы, исходное значение, на какой странице окна её ручка и что нужно, чтобы её видеть или менять. `engineering` — менять её нужно ещё и с инженерным правом. О закрытых сказано, что они есть и почему закрыты.",
                json!({}),
                listed_shape(),
                &[],
            ),
            reading(
                GET,
                "Значения настроек: названных или всех, что открыты клиенту. С версией, которую ждёт settings.set.",
                json!({ "names": names_schema("Чьи значения. Без имён — всех открытых.") }),
                json!({
                    "type": "object",
                    "properties": {
                        "version": { "type": "integer" },
                        "values": { "type": "object" },
                        "hidden": names_schema("В этих лежат пути, к которым клиента не пускали."),
                        "trouble": { "type": "string", "description": "Почему последние перемены ещё не в файле настроек." },
                    },
                    "required": ["version", "values"],
                }),
                &[reasons::SETTING_UNKNOWN, reasons::SETTING_CLOSED],
            ),
        ]
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        match asked.query {
            LIST => {
                let _: Nothing = read(asked.input)?;
                Ok(self.list_page(asked))
            }
            GET => self.values(asked),
            _ => Err(Refusal::new(RefusalCode::UnknownOperation)),
        }
    }
}

impl Actions for SettingsPort {
    fn list(&self) -> Vec<Capability> {
        let expected = json!({
            "type": "integer",
            "description": "Версия из settings.get. С тех пор кто-то менял эти же настройки — отказ.",
        });
        vec![
            action(
                SET,
                "Меняет названные настройки разом: все или ни одной. В историю правок это не идёт.",
                json!({
                    "values": { "type": "object", "description": "Имя и новое значение. null — исходное, если настройка может отсутствовать." },
                    "expected": expected.clone(),
                }),
                &["values"],
            ),
            action(
                RESET,
                "Возвращает названным настройкам исходные значения.",
                json!({ "names": names_schema("Какие вернуть."), "expected": expected }),
                &["names"],
            ),
        ]
    }

    fn is_about_project(&self, _: &str, _: &Value) -> bool {
        false
    }

    fn access(&self, action: &str, input: &Value) -> Result<Vec<Access>, Refusal> {
        let mut needed = Vec::new();
        let values = wish(action, input)?.values;
        // Ход вычислений меняют с инженерным правом вдобавок к праву на настройки.
        if values
            .iter()
            .any(|(setting, _)| setting.field.how.is_engineering)
        {
            needed.push(Right::Engineering.into());
        }
        for (setting, value) in values {
            let Some(right) = file_right(setting) else {
                continue;
            };
            let paths = paths_in(&value);
            if paths.is_empty() {
                // Место отменяют, а не называют: на это нужно право без оговорок о папках.
                needed.push(right.into());
            }
            needed.extend(paths.into_iter().map(|path| Access {
                right,
                path: Some(place_of(setting, path)),
            }));
        }
        Ok(needed)
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        self.change(asked, wish(action, input)?)
    }
}

/// Чтение без условий.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Nothing {}

fn read<T: DeserializeOwned>(input: &Value) -> Result<T, Refusal> {
    let nothing = json!({});
    let input = if input.is_null() { &nothing } else { input };
    // Слова разбора повторили бы присланное, поэтому отвечают без них: какой вход нужен, сказано в описании.
    T::deserialize(input).map_err(|_| {
        let refusal = Refusal::new(RefusalCode::Malformed).because(reasons::MESSAGE_MALFORMED);
        refusal.in_field("input")
    })
}

fn wish(action: &str, input: &Value) -> Result<Wish, Refusal> {
    match action {
        SET => {
            let SetInput { values, expected } = read(input)?;
            let values = values.into_iter().map(|(name, value)| {
                let setting = open(&name)?;
                Ok::<_, Refusal>((setting, checked(setting, value)?))
            });
            Ok(Wish {
                wanted: Wanted::Values,
                values: values.collect::<Result<_, _>>()?,
                expected,
            })
        }
        RESET => {
            let ResetInput { names, expected } = read(input)?;
            let values = named(&names)?.into_iter();
            Ok(Wish {
                wanted: Wanted::Reset,
                values: values.map(|own| (own, own.usual().clone())).collect(),
                expected,
            })
        }
        _ => Err(Refusal::new(RefusalCode::UnknownOperation).because(reasons::ACTION_UNKNOWN)),
    }
}

/// Настройки с этими именами, каждая по разу.
fn named(names: &[String]) -> Result<Vec<&'static Setting>, Refusal> {
    let mut seen = BTreeSet::new();
    let once = names.iter().filter(|name| seen.insert(name.as_str()));
    once.map(|name| open(name)).collect()
}

/// Настройка, о которой с чужой программой вообще говорят.
fn open(name: &str) -> Result<&'static Setting, Refusal> {
    match registry::find(name) {
        Some(setting) if setting.is_closed() => Err(Refusal::new(RefusalCode::Forbidden)
            .because(reasons::SETTING_CLOSED)
            .in_field(field_of(setting))),
        Some(setting) => Ok(setting),
        None => Err(Refusal::new(RefusalCode::NotFound)
            .because(reasons::SETTING_UNKNOWN)
            .in_field(format!("settings.{name}"))),
    }
}

/// Годится ли значение. Чужая программа называет его точно, поэтому за край не прижимают, а отказывают: иначе она считала бы,
/// что получила своё.
fn checked(setting: &Setting, value: Value) -> Result<Value, Refusal> {
    if !is_of_sane_size(&value) {
        return Err(Refusal::new(RefusalCode::OutOfRange)
            .because(reasons::SETTING_TOO_LARGE)
            .in_field(field_of(setting)));
    }
    // Пределы раньше вида: 500 не лезет и в само поле, но сказать надо о пределах, а не о том, что это не число.
    let number = value.as_f64().zip(setting.field.how.limits);
    if let Some((number, limits)) = number
        && !limits.contain(number)
    {
        return Err(Refusal::new(RefusalCode::OutOfRange)
            .because(reasons::SETTING_OUT_OF_RANGE)
            .in_field(field_of(setting))
            .with("least", limits.least)
            .with("most", limits.most));
    }
    if !setting.field.accepts(&value) {
        return Err(Refusal::new(RefusalCode::Malformed)
            .because(reasons::SETTING_WRONG_VALUE)
            .in_field(field_of(setting)));
    }
    Ok(value)
}

/// Длиннее не бывает ни путь, ни имя. Не настройка: предел бережёт память и файл от чужой ошибки, а человеку столько не
/// понадобится.
const LONGEST_TEXT: usize = 4096;
/// Столько строк в списке: эффектов, форматов, файлов. Не настройка по той же причине.
const LONGEST_LIST: usize = 1000;

fn is_of_sane_size(value: &Value) -> bool {
    match value {
        Value::String(text) => text.len() <= LONGEST_TEXT,
        Value::Array(list) => list.len() <= LONGEST_LIST && list.iter().all(is_of_sane_size),
        Value::Object(fields) => {
            fields.len() <= LONGEST_LIST && fields.values().all(is_of_sane_size)
        }
        _ => true,
    }
}

fn field_of(setting: &Setting) -> String {
    format!("settings.{}", setting.name)
}

/// Право, без которого этой настройки не показывают. `None` — в ней нет путей.
fn file_right(setting: &Setting) -> Option<Right> {
    match setting.field.how.audience {
        Audience::Place(PlaceUse::Reads) => Some(Right::ReadFiles),
        Audience::Place(PlaceUse::Writes) => Some(Right::WriteFiles),
        _ => None,
    }
}

/// Права, которых может потребовать названная настройка: та, что меняет ход вычислений, и та, что называет место на диске.
fn rights_of_values() -> Vec<Right> {
    let settings = registry::settings().iter();
    let engineering = settings
        .clone()
        .filter(|setting| setting.field.how.is_engineering)
        .map(|_| Right::Engineering);
    let all: BTreeSet<Right> = engineering.chain(settings.filter_map(file_right)).collect();
    all.into_iter().collect()
}

/// Пути, которые лежат в значении: один, несколько или ни одного.
fn paths_in(value: &Value) -> Vec<&str> {
    match value {
        Value::Array(list) => list.iter().filter_map(Value::as_str).collect(),
        value => value.as_str().into_iter().collect(),
    }
}

fn is_cache_folder(setting: &Setting) -> bool {
    setting.key.0 == ["storage", "folder"]
}

/// Какое место настройка займёт на самом деле: кеш не рассыпают рядом с чужими файлами.
fn place_of(setting: &Setting, named: &str) -> String {
    if is_cache_folder(setting) {
        let corner = storage::corner_in(Path::new(named));
        corner.to_string_lossy().into_owned()
    } else {
        named.to_owned()
    }
}

/// Значение с настоящими путями вместо присланных. Папку, в которую программа будет писать, заводят сразу: беда с ней видна
/// тому, кто просил.
fn settled(setting: &Setting, value: &Value, asked: &Asked) -> Result<Value, Refusal> {
    let unusable = || {
        let refusal = Refusal::new(RefusalCode::NotAllowedHere).because(reasons::SETTING_FOLDER);
        refusal.in_field(field_of(setting))
    };
    let real = |named: &str| -> Result<PathBuf, Refusal> {
        // Право на это место проверило ядро, и другого оно не раскрывало.
        let real = asked.real(&place_of(setting, named)).ok_or_else(unusable)?;
        let real = real.as_path().to_owned();
        if setting.field.how.audience == Audience::Place(PlaceUse::Writes) {
            std::fs::create_dir_all(&real).map_err(|_| unusable())?;
        }
        Ok(real)
    };
    // Путь, который не записать буквами, в файл настроек не положить.
    let text = |named: &str| {
        let real = real(named)?;
        real.to_str().map(Value::from).ok_or_else(unusable)
    };
    match value {
        Value::String(named) => text(named),
        Value::Array(_) => paths_in(value).into_iter().map(text).collect(),
        other => Ok(other.clone()),
    }
}

/// Что отдаёт `settings.list`: по настройке на строку, с именами полей из [`described`].
fn listed_shape() -> Value {
    json!({ "type": "array", "items": {
        "type": "object",
        "properties": {
            "name": { "type": "string" },
            "summary": { "type": "string" },
            "applies": { "enum": ["at_once", "after_restart"] },
            "page": { "type": "string", "description": "Страница окна настроек, где лежит та же ручка." },
            "access": { "enum": ["open", "owner_only", "place"] },
            "why": { "type": "string", "description": "Почему настройку меняет только хозяин." },
            "schema": { "type": "object", "additionalProperties": true, "description": "Каким бывает значение." },
            "also_needs": { "type": "string", "description": "Право, без которого это место не назвать." },
            "engineering": { "type": "boolean", "description": "Менять её нужно ещё и с инженерным правом. Поля нет — не нужно." },
        },
        "required": ["name", "summary", "applies", "access"],
    } })
}

/// Описание одной настройки. Имена здесь — часть языка: по ним чужая программа строит свою форму.
fn described(setting: &Setting) -> Value {
    let field = &setting.field;
    let mut told = json!({
        "name": setting.name,
        "summary": field.told,
        "applies": field.how.applies,
    });
    if let Some(page) = field.how.page {
        told["page"] = json!(page);
    }
    match field.how.audience {
        Audience::OwnerOnly(why) => {
            told["access"] = "owner_only".into();
            told["why"] = json!(why);
        }
        _ => {
            told["access"] = "open".into();
            told["schema"] = setting.schema();
        }
    }
    if let Some(right) = file_right(setting) {
        told["access"] = "place".into();
        told["also_needs"] = json!(right);
    }
    if setting.field.how.is_engineering {
        told["engineering"] = true.into();
    }
    told
}

fn tell_trouble(told: &mut Value, trouble: Option<&WorkspaceError>) {
    if let Some(trouble) = trouble {
        told["trouble"] = reason_of(trouble).into();
    }
}

const fn reason_of(trouble: &WorkspaceError) -> &'static str {
    match trouble {
        WorkspaceError::Malformed { .. } => reasons::SETTINGS_FILE_DAMAGED,
        WorkspaceError::UnsupportedVersion { .. } => reasons::SETTINGS_FILE_NEWER,
        _ => reasons::SETTINGS_NOT_WRITTEN,
    }
}

fn not_set(why: NotSet) -> Refusal {
    match why {
        NotSet::MovedOn { version, names } => Refusal::new(RefusalCode::Conflict)
            .because(reasons::SETTINGS_MOVED_ON)
            .in_field("expected")
            .with("version", version)
            .with("names", json!(names)),
        NotSet::Ending => Refusal::new(RefusalCode::Unavailable).because(reasons::SESSION_CLOSING),
    }
}

fn names_schema(told: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": told })
}

fn reading(
    id: &str,
    summary: &str,
    properties: Value,
    output: Value,
    refusals: &[&str],
) -> Capability {
    let query = capability(id, summary, (properties, &[]), output);
    Capability {
        kind: CapabilityKind::Query,
        rights: vec![Right::ReadSettings],
        refusals: refusals.iter().map(|name| (*name).to_owned()).collect(),
        ..query
    }
}

fn action(id: &str, summary: &str, properties: Value, required: &[&str]) -> Capability {
    let output = json!({
        "type": "object",
        "properties": {
            "version": { "type": "integer" },
            "changed": names_schema("Что стало другим."),
            "trouble": { "type": "string", "description": "Почему перемена пока живёт только в памяти." },
        },
        "required": ["version", "changed"],
    });
    let refusals = [
        reasons::SETTING_UNKNOWN,
        reasons::SETTING_CLOSED,
        reasons::SETTING_WRONG_VALUE,
        reasons::SETTING_OUT_OF_RANGE,
        reasons::SETTING_TOO_LARGE,
        reasons::SETTINGS_MOVED_ON,
        reasons::SESSION_CLOSING,
        reasons::SETTING_FOLDER,
        reasons::OUTSIDE_FOLDERS,
    ];
    Capability {
        rights_by_input: rights_of_values(),
        refusals: refusals.map(str::to_owned).to_vec(),
        ..capability(id, summary, (properties, required), output)
    }
}

fn capability(
    id: &str,
    summary: &str,
    (properties, required): (Value, &[&str]),
    output: Value,
) -> Capability {
    Capability {
        id: id.to_owned(),
        kind: CapabilityKind::Action,
        summary: summary.to_owned(),
        input: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
        output,
        rights: vec![Right::ChangeSettings],
        rights_by_input: Vec::new(),
        // Настройки у программы одни на все ветки.
        acts_on: ActsOn::Whole,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Пределы человек объявил дробью: 0.1 и есть 0.1, а не ближайшее к нему число другой точности.
    #[test]
    fn every_limit_is_a_value_that_may_be_set() {
        let mut checked_limits = 0;
        for setting in registry::settings() {
            let Some(limits) = setting.field.how.limits else {
                continue;
            };
            for edge in [limits.least, limits.most] {
                let written = match edge.fract() == 0.0 {
                    true => Value::from(edge as i64),
                    false => edge
                        .to_string()
                        .parse()
                        .map_or(Value::Null, |edge: f64| edge.into()),
                };
                let taken = checked(setting, written.clone());
                assert!(taken.is_ok(), "{}: {written}", setting.name);
                checked_limits += 1;
            }
        }
        assert!(checked_limits > 50);
        for name in ["tables.count_seconds", "charts.seconds"] {
            let setting = registry::find(name).unwrap();
            assert!(checked(setting, json!(0.1)).is_ok(), "{name}");
            assert_eq!(setting.schema()["minimum"], 0.1, "{name}");
        }
    }
}
