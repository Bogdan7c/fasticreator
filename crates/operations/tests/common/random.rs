//! Случайный вход по самой схеме операции: то, что схема разрешает, клиент со стороны однажды пришлёт.
//!
//! Отсчёт от примера: каждое место входа либо остаётся как в примере, либо заменяется случайным значением того же места
//! схемы. Так вход доходит до правил документа, а не застревает на разборе. Случай задан зерном: прогон повторим.
use super::Demo;
use operations::{Description, language::description};
use protocol::{Command, ObjectId};
use serde_json::{Map, Value, json};

/// Глубже вложенное не наращивают: форма «между двумя формами» иначе не кончилась бы.
const DEEPEST: usize = 14;
/// Доля мест, которые остаются как в примере, из ста.
const KEPT: u64 = 88;
/// Доля необязательных полей, которые называют, из ста.
const NAMED: u64 = 30;

/// Генератор xorshift: своей библиотеки случайного у языка нет, а проверке хватает и такого.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() % end.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        items.get(self.below(items.len()))
    }
}

/// Всё, из чего складывают вход: схемы, объекты демо и имена ручек с их описаниями.
pub struct Words {
    language: Value,
    objects: Vec<ObjectId>,
    /// Ручки клипов демо, какими их называют `key.set` и соседи.
    knobs: Vec<Value>,
    /// Ручки по семействам: имя и описание вида.
    families: Vec<Vec<(String, Value)>>,
}

const TIMES: &[&str] = &[
    "0s", "0.5s", "1s", "1.5s", "2s", "4s", "5s", "8s", "9.5s", "30s", "50s", "-1s", "-0.2s",
    "0.001s", "1/3s",
];
const TEXTS: &[&str] = &[
    "",
    "Привет",
    "Hi there 12",
    "clip:5",
    " ",
    "\n",
    "Две\nстроки",
];
const NUMBERS: &[f64] = &[
    0.0, 1.0, -1.0, 0.5, 2.0, 7.0, 40.0, 100.0, -250.0, 1e4, -1e5, 1e30, 3e38, -3e38,
];

impl Words {
    pub fn new(demo: &Demo, objects: Vec<ObjectId>) -> Self {
        let language = description();
        let mut knobs = Vec::new();
        for clip in objects
            .iter()
            .filter(|own| matches!(own, ObjectId::Clip(_)))
        {
            let read = super::read(&demo.project, "clip.knobs", &json!({ "clip": clip }));
            let own = read.as_array().into_iter().flatten();
            knobs.extend(own.map(|knob| knob["knob"].clone()));
        }
        let described = |owner: &Value| {
            let knobs = owner["knobs"].as_array().into_iter().flatten();
            let named = knobs.map(|knob| {
                (
                    knob["name"].as_str().unwrap().to_owned(),
                    knob["shape"].clone(),
                )
            });
            named.collect::<Vec<_>>()
        };
        let families = language["knobs"].as_array().unwrap().iter().map(described);
        let effects = language["effects"]
            .as_array()
            .unwrap()
            .iter()
            .map(described);
        let families = families.chain(effects).collect();
        Self {
            language,
            objects,
            knobs,
            families,
        }
    }

    /// Вход операции: пример, в котором случайные места случайны.
    pub fn command(&self, demo: &Demo, operation: &Description, dice: &mut Dice) -> Command {
        let example = demo.example(operation);
        let schema = &self.language["commands"]["operations"][operation.name]["input"];
        Command {
            input: self.value(schema, Some(&example.input), dice, 0),
            ..example
        }
    }

    fn target<'a>(&'a self, schema: &'a Value) -> &'a Value {
        let link = schema.get("$ref").and_then(Value::as_str);
        match link.and_then(|link| link.strip_prefix("#/input_types/")) {
            Some(name) => self.target(&self.language["input_types"][name]),
            None => schema,
        }
    }

    fn value(&self, schema: &Value, own: Option<&Value>, dice: &mut Dice, depth: usize) -> Value {
        let schema = self.target(schema);
        let own = own.filter(|_| depth == 0 || dice.chance(KEPT));
        if let Some(own) = own
            && !own.is_object()
            && !own.is_array()
        {
            return own.clone();
        }
        let Some(rules) = schema.as_object() else {
            return own.cloned().unwrap_or_else(|| json!("nonsense"));
        };
        if rules.contains_key("x-knob") {
            return dice.pick(&self.knobs).cloned().unwrap_or(Value::Null);
        }
        if let Some(kind) = rules.get("x-object").and_then(Value::as_str) {
            return self.object(kind, dice);
        }
        if rules.contains_key("x-clock") {
            return dice.pick(TIMES).map(|time| json!(time)).unwrap_or_default();
        }
        if let Some(branches) = rules.get("oneOf").or_else(|| rules.get("anyOf")) {
            let branches = branches.as_array().unwrap();
            let same =
                own.and_then(|own| branches.iter().find(|branch| self.looks_like(branch, own)));
            let branch = match same {
                Some(same) => same,
                None => dice.pick(branches).unwrap(),
            };
            return self.value(branch, own.filter(|_| same.is_some()), dice, depth + 1);
        }
        if let Some(fixed) = rules.get("const") {
            return fixed.clone();
        }
        if let Some(allowed) = rules.get("enum").and_then(Value::as_array) {
            return dice.pick(allowed).cloned().unwrap_or(Value::Null);
        }
        if rules.contains_key("x-knobs") && !rules.contains_key("properties") {
            return self.knob_values(rules, own, dice);
        }
        let word = match rules.get("type") {
            Some(Value::Array(words)) => dice.pick(words).cloned().unwrap_or(Value::Null),
            Some(word) => word.clone(),
            None => return own.cloned().unwrap_or(Value::Null),
        };
        match word.as_str().unwrap_or_default() {
            "object" => self.table(rules, own, dice, depth),
            "array" => self.list(rules, own, dice, depth),
            "string" => self.text(rules, dice),
            "boolean" => json!(dice.chance(50)),
            "integer" => json!(match dice.below(6) {
                0..=3 => dice.below(4) as i64,
                4 => 100,
                _ => -1,
            }),
            "number" => json!(self.number(rules, dice)),
            _ => Value::Null,
        }
    }

    fn object(&self, kind: &str, dice: &mut Dice) -> Value {
        let own: Vec<_> = self
            .objects
            .iter()
            .filter(|own| own.kind().word() == kind)
            .collect();
        if own.is_empty() || dice.chance(6) {
            return match kind {
                "look" => json!("look:1/look-99"),
                "format" => json!("format:format-99"),
                "pin" | "zone" | "force" => json!(format!("{kind}:1/99999")),
                _ => json!(format!("{kind}:99999")),
            };
        }
        json!(dice.pick(&own))
    }

    fn number(&self, rules: &Map<String, Value>, dice: &mut Dice) -> f64 {
        let edge = |name: &str| rules.get(name).and_then(Value::as_f64);
        match (edge("x-minimum"), edge("x-maximum")) {
            (Some(least), Some(most)) if dice.chance(75) => {
                least + (most - least) * dice.below(101) as f64 / 100.0
            }
            _ => dice.pick(NUMBERS).copied().unwrap_or_default(),
        }
    }

    fn text(&self, rules: &Map<String, Value>, dice: &mut Dice) -> Value {
        let pattern = rules
            .get("pattern")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let pool: &[&str] = match pattern {
            _ if pattern.starts_with("^#") => &["#ff0000", "#00ff0080", "#12345"],
            _ if pattern.starts_with("^[a-z][a-z0-9_-]*") => &[
                "confetti",
                "vignette",
                "gaussian_blur",
                "cross_dissolve",
                "compressor",
                "size",
                "nobody",
                "look-2",
                "outside-1",
                "flat_red",
            ],
            _ if pattern.contains("(/[0-9]+)?$") => &["1", "2", "0", "1/3", "30000/1001", "400"],
            _ if pattern.contains("[0-9a-f]") => &["00000000000000a1", "zz"],
            _ => TEXTS,
        };
        dice.pick(pool).map(|text| json!(text)).unwrap_or_default()
    }

    /// Значения ручек: имена берут из одного семейства, а значение — по описанию ручки, иногда не то.
    fn knob_values(
        &self,
        rules: &Map<String, Value>,
        own: Option<&Value>,
        dice: &mut Dice,
    ) -> Value {
        let mut values = own.and_then(Value::as_object).cloned().unwrap_or_default();
        // Имена в примере подсказывают, какое семейство здесь к месту.
        let first = values.keys().next().cloned();
        let families: Vec<_> = self.families.iter().collect();
        let fitting = families.iter().find(|family| {
            let mut names = family.iter().map(|(name, _)| Some(name) == first.as_ref());
            names.any(|same| same)
        });
        let family = match fitting.filter(|_| dice.chance(85)) {
            Some(family) => *family,
            None => match dice.pick(&families) {
                Some(family) => *family,
                None => return Value::Object(values),
            },
        };
        for _ in 0..dice.below(3) {
            if let Some((name, shape)) = dice.pick(family) {
                values.insert(name.clone(), self.knob_value(shape, dice));
            }
        }
        // Вынесенные наружу ручки носят значения в обёртке: её покажет сама схема.
        let inner = rules.get("patternProperties").and_then(Value::as_object);
        let inner = inner.and_then(|inner| inner.values().next());
        let is_wrapped = inner.is_some_and(|inner| inner["$ref"] == "#/input_types/OutsideValue");
        if is_wrapped {
            for value in values.values_mut() {
                if value.get("words").is_none() && value.get("picture").is_none() {
                    *value = json!({ "knob": value.clone() });
                }
            }
        }
        Value::Object(values)
    }

    fn knob_value(&self, shape: &Value, dice: &mut Dice) -> Value {
        if dice.chance(8) {
            return dice
                .pick(&[
                    json!(true),
                    json!("nobody"),
                    json!(3e38),
                    json!({ "vector": [1.0, 2.0] }),
                ])
                .unwrap()
                .clone();
        }
        let kind = shape.as_str().map(str::to_owned);
        let kind = kind
            .or_else(|| shape.as_object()?.keys().next().cloned())
            .unwrap_or_default();
        let inside = &shape[&kind];
        let within = |dice: &mut Dice| {
            let (least, most) = (
                inside["limits"]["least"].as_f64(),
                inside["limits"]["most"].as_f64(),
            );
            let (least, most) = (least.unwrap_or(0.0), most.unwrap_or(1.0));
            least + (most - least) * dice.below(101) as f64 / 100.0
        };
        match kind.as_str() {
            "number" => json!(within(dice)),
            "flag" => json!(dice.chance(50)),
            "choice" => {
                match dice.pick(inside["options"].as_array().map_or(&[][..], Vec::as_slice)) {
                    Some(option) => option["name"].clone(),
                    None => json!("nobody"),
                }
            }
            "color" => json!({ "color": [0.2, 0.4, 0.6, 1.0] }),
            "vector" => {
                let size = inside["size"].as_u64().unwrap_or(2);
                json!({ "vector": (0..size).map(|_| within(dice)).collect::<Vec<_>>() })
            }
            "gradient" => json!({ "gradient": [
                { "at": 0.0, "color": [1.0, 0.0, 0.0, 1.0] }, { "at": 1.0, "color": [0.0, 0.0, 1.0, 1.0] }
            ] }),
            "drawn_form" => json!({ "form": { "drawn": [
                { "at": [0.0, 0.0] }, { "at": [30.0, 0.0] }, { "at": [30.0, 40.0] }
            ] } }),
            _ => json!(1),
        }
    }

    fn list(
        &self,
        rules: &Map<String, Value>,
        own: Option<&Value>,
        dice: &mut Dice,
        depth: usize,
    ) -> Value {
        if let Some(first) = rules.get("prefixItems").and_then(Value::as_array) {
            let own = own.and_then(Value::as_array);
            let item = |(index, schema): (usize, &Value)| {
                (own.and_then(|own| own.get(index)).cloned(), schema.clone())
            };
            let items: Vec<_> = first.iter().enumerate().map(item).collect();
            let items = items.into_iter();
            return items
                .map(|(own, schema)| self.value(&schema, own.as_ref(), dice, depth + 1))
                .collect();
        }
        let schema = rules.get("items").unwrap_or(&Value::Null);
        let edge = |name: &str| {
            rules
                .get(name)
                .and_then(Value::as_u64)
                .map(|edge| edge as usize)
        };
        let own = own.and_then(Value::as_array).cloned().unwrap_or_default();
        let wanted = match dice.below(10) {
            _ if depth > DEEPEST => 0,
            0..=5 if !own.is_empty() => own.len(),
            0 => 0,
            other => 1 + other % 3,
        };
        let wanted = wanted
            .max(edge("minItems").unwrap_or(0))
            .min(edge("maxItems").unwrap_or(usize::MAX));
        (0..wanted)
            .map(|index| self.value(schema, own.get(index), dice, depth + 1))
            .collect()
    }

    fn table(
        &self,
        rules: &Map<String, Value>,
        own: Option<&Value>,
        dice: &mut Dice,
        depth: usize,
    ) -> Value {
        let own = own.and_then(Value::as_object);
        let required = rules.get("required").and_then(Value::as_array);
        let is_required =
            |name: &str| required.is_some_and(|all| all.iter().any(|own| own == name));
        let mut table = Map::new();
        let known = rules.get("properties").and_then(Value::as_object);
        for (name, schema) in known.into_iter().flatten() {
            let mine = own.and_then(|own| own.get(name));
            let is_named =
                mine.is_some() || is_required(name) || (depth < DEEPEST && dice.chance(NAMED));
            if is_named {
                table.insert(name.clone(), self.value(schema, mine, dice, depth + 1));
            }
        }
        // Таблица с именами ручек: движения.
        let named = rules.get("patternProperties").and_then(Value::as_object);
        if let Some(schema) = named.and_then(|named| named.values().next()) {
            for (name, value) in own.into_iter().flatten() {
                table.insert(
                    name.clone(),
                    self.value(schema, Some(value), dice, depth + 1),
                );
            }
            let family = dice.pick(&self.families);
            if let Some((name, _)) = family.and_then(|family| dice.pick(family))
                && depth < DEEPEST
            {
                table.insert(name.clone(), self.value(schema, None, dice, depth + 1));
            }
        }
        if known.is_none() && named.is_none() {
            return own.map_or_else(|| json!({}), |own| Value::Object(own.clone()));
        }
        Value::Object(table)
    }

    /// Эта ли ветка схемы у значения: у вариантов языка имя — единственный ключ или само слово.
    fn looks_like(&self, branch: &Value, own: &Value) -> bool {
        let branch = self.target(branch);
        if let Some(fixed) = branch.get("const") {
            return fixed == own;
        }
        if let Some(allowed) = branch.get("enum").and_then(Value::as_array) {
            return allowed.contains(own);
        }
        if let Some(inner) = branch
            .get("oneOf")
            .or_else(|| branch.get("anyOf"))
            .and_then(Value::as_array)
        {
            return inner.iter().any(|inner| self.looks_like(inner, own));
        }
        match (branch.get("type").and_then(Value::as_str), own) {
            (Some("object"), Value::Object(fields)) => {
                let known = branch.get("properties").and_then(Value::as_object);
                known.is_none_or(|known| fields.keys().all(|name| known.contains_key(name)))
            }
            (Some("array"), Value::Array(_)) => true,
            (Some("string"), Value::String(_)) => true,
            (Some("number" | "integer"), Value::Number(_)) => true,
            (Some("boolean"), Value::Bool(_)) => true,
            (Some("null"), Value::Null) => true,
            _ => false,
        }
    }
}
