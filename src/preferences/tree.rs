//! Настройки деревом значений: так до любой доходят по её ключу, не зная типов. Дерево — всегда копия: сами настройки меняют,
//! собирая его обратно, и негодное значение до них не доходит.
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

/// Дерево настроек. Отсутствующее в нём стоит как `null`.
pub fn tree_of(settings: &impl Serialize) -> Value {
    // Разделы состоят из чисел, слов и списков: такое в дерево складывается всегда.
    let mut tree = serde_json::to_value(settings).unwrap_or_default();
    shorten(&mut tree);
    tree
}

/// Собирает настройки обратно. `None` — среди значений есть негодное.
pub fn settings_of<T: DeserializeOwned>(tree: &Value) -> Option<T> {
    T::deserialize(tree).ok()
}

/// Значение по ключу: `["noise", "frames"]`.
pub fn at<'a, Part: AsRef<str>>(tree: &'a Value, key: &[Part]) -> Option<&'a Value> {
    key.iter()
        .try_fold(tree, |tree, part| tree.get(part.as_ref()))
}

/// Ставит значение, заводя недостающие таблицы.
pub fn put<Part: AsRef<str>>(tree: &mut Value, key: &[Part], value: Value) {
    let Some((part, rest)) = key.split_first() else {
        *tree = value;
        return;
    };
    if !tree.is_object() {
        *tree = Value::Object(Map::new());
    }
    if let Some(table) = tree.as_object_mut() {
        let place = table.entry(part.as_ref()).or_insert(Value::Null);
        put(place, rest, value);
    }
}

/// Дроби настроек одинарной точности, а дерево держит двойную: 0.12 выглядело бы в нём как 0.11999999731779099. Человеку и в
/// файл идёт самая короткая запись, из которой получается то же число.
fn shorten(tree: &mut Value) {
    match tree {
        Value::Array(list) => list.iter_mut().for_each(shorten),
        Value::Object(table) => table.values_mut().for_each(shorten),
        Value::Number(number) if number.is_f64() => {
            let short = number.as_f64().and_then(shortest);
            if let Some(short) = short.and_then(serde_json::Number::from_f64) {
                *number = short;
            }
        }
        _ => {}
    }
}

/// `None` — число двойной точности, и сокращать его нельзя.
pub(super) fn shortest(number: f64) -> Option<f64> {
    let single = number as f32;
    let is_single = f64::from(single) == number;
    is_single.then(|| single.to_string().parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_are_as_short_as_the_person_wrote_them() {
        let tree =
            tree_of(&json!({ "a": f64::from(0.12_f32), "b": [f64::from(3.3_f32)], "c": 0.1 }));
        // Последнее — двойной точности: его не трогают.
        assert_eq!(tree.to_string(), r#"{"a":0.12,"b":[3.3],"c":0.1}"#);
        assert_eq!(tree["a"].as_f64().unwrap() as f32, 0.12_f32);
    }

    #[test]
    fn a_value_is_reached_by_its_key() {
        let mut tree = json!({ "noise": { "frames": 3 } });
        put(&mut tree, &["noise", "strength"], json!(50));
        put(&mut tree, &["door", "web"], json!(true));
        assert_eq!(at(&tree, &["noise", "frames"]), Some(&json!(3)));
        assert_eq!(at(&tree, &["door", "web"]), Some(&json!(true)));
        assert_eq!(at(&tree, &["noise", "gone"]), None);
    }
}
