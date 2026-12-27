//! Плохой вход: пример операции, в котором одно значение испорчено.
use protocol::ObjectId;
use serde_json::{Value, json};

/// Портит вход: по одному значению за раз, остальное остаётся верным.
pub fn spoil(input: &Value, objects: &[ObjectId], tell: &mut impl FnMut(Value)) {
    let mut paths = Vec::new();
    leaves(input, &mut Vec::new(), &mut paths);
    for path in paths {
        let own = at(input, &path).clone();
        for other in worse(&own, objects) {
            let mut spoilt = input.clone();
            *at_mut(&mut spoilt, &path) = other;
            tell(spoilt);
        }
    }
}

#[derive(Clone)]
enum Step {
    Field(String),
    Item(usize),
}

fn leaves(value: &Value, path: &mut Vec<Step>, found: &mut Vec<Vec<Step>>) {
    found.push(path.clone());
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                path.push(Step::Field(name.clone()));
                leaves(field, path, found);
                path.pop();
            }
        }
        // Дальше третьего элемента списки однообразны.
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate().take(3) {
                path.push(Step::Item(index));
                leaves(item, path, found);
                path.pop();
            }
        }
        _ => {}
    }
}

fn at<'a>(value: &'a Value, path: &[Step]) -> &'a Value {
    path.iter().fold(value, |value, step| match step {
        Step::Field(name) => &value[name],
        Step::Item(index) => &value[index],
    })
}

fn at_mut<'a>(value: &'a mut Value, path: &[Step]) -> &'a mut Value {
    path.iter().fold(value, |value, step| match step {
        Step::Field(name) => &mut value[name],
        Step::Item(index) => &mut value[index],
    })
}

fn worse(own: &Value, objects: &[ObjectId]) -> Vec<Value> {
    match own {
        Value::Null => vec![json!("nonsense")],
        Value::Bool(own) => vec![json!(!own), json!("nonsense")],
        Value::Number(_) => vec![
            json!(0),
            json!(-1),
            json!(100_000),
            json!(1e12),
            json!("nonsense"),
        ],
        Value::String(text) => match text.parse::<ObjectId>() {
            Ok(object) => {
                let same = objects.iter().filter(|other| other.kind() == object.kind());
                let same = same.filter(|other| **other != object);
                let (word, _) = text.split_once(':').unwrap();
                let gone = match text.split_once('/') {
                    Some((owner, _)) => format!("{owner}/999999"),
                    None => format!("{word}:999999"),
                };
                let gone = [gone, "marker:999999".to_owned(), "nonsense".to_owned()];
                same.map(ToString::to_string)
                    .chain(gone)
                    .map(Value::from)
                    .collect()
            }
            Err(_) if text.ends_with('s') && text.parse::<f64>().is_err() => {
                ["-5s", "0s", "0.001s", "20.5s", "1000000s", "nonsense"]
                    .map(Value::from)
                    .to_vec()
            }
            Err(_) => vec![
                json!(""),
                json!("nonsense"),
                json!("я".repeat(300)),
                json!("0"),
                json!("100000"),
                json!(7),
            ],
        },
        Value::Array(items) => {
            let twice = items.iter().chain(items).cloned().collect::<Vec<_>>();
            vec![json!([]), json!(twice), json!(7)]
        }
        Value::Object(fields) => {
            let mut more = fields.clone();
            more.insert("nonsense".to_owned(), json!(1));
            let mut fewer = fields.clone();
            let first = fields.keys().next().cloned();
            first.map(|first| fewer.remove(&first));
            let mut worse = vec![
                Value::Object(more),
                Value::Object(fewer),
                json!({}),
                json!(7),
            ];
            if ["named", "own", "lut"]
                .iter()
                .any(|kind| fields.contains_key(*kind))
            {
                worse.extend(wrong_effects());
            }
            worse
        }
    }
}

/// Эффекты, которые разберутся, но не подойдут.
fn wrong_effects() -> Vec<Value> {
    let numbers = json!({ "name": "broken", "cube": {
        "side": 2, "low": [0, 0, 0], "high": [1, 1, 1], "colors": "AAAAAA==" } });
    vec![
        json!({ "named": { "name": "gaussian_blur" } }),
        json!({ "named": { "name": "cross_dissolve" } }),
        json!({ "named": { "name": "compressor" } }),
        json!({ "lut": { "table": { "print": "0000000000000000" } } }),
        json!({ "lut": { "table": { "numbers": numbers } } }),
    ]
}
