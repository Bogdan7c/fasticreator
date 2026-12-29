//! Разбор JSON, который ничего не теряет молча.
//!
//! Обычный разбор из двух ключей с одним именем берёт последний, и при записи обратно первый исчез бы вместе со всем, что под ним лежит.
//! Здесь такой файл — испорченный: его не трогают, пока человек не решит сам, какой из двух ему нужен.
use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

pub(super) fn parse(text: &str) -> Result<Value, serde_json::Error> {
    serde_json::from_str::<Strict>(text).map(|strict| strict.0)
}

struct Strict(Value);

impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        source.deserialize_any(AnyValue).map(Self)
    }
}

struct AnyValue;

impl<'de> Visitor<'de> for AnyValue {
    type Value = Value;

    fn expecting(&self, words: &mut fmt::Formatter<'_>) -> fmt::Result {
        words.write_str("any JSON value")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_string<E>(self, value: String) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(Strict(value)) = list.next_element()? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Value, A::Error> {
        let mut known = Map::new();
        while let Some(name) = fields.next_key::<String>()? {
            if known.contains_key(&name) {
                return Err(A::Error::custom(format!("`{name}` is written twice")));
            }
            let Strict(value) = fields.next_value()?;
            known.insert(name, value);
        }
        Ok(Value::Object(known))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Годный файл читается так же, как обычным разбором, до последнего знака.
    #[test]
    fn a_good_file_reads_the_same_as_ever() {
        let text = r#"{"a": [null, true, -7, 18446744073709551615, 0.1, 1e300, "тёплый\n", {}], "b": {"c": [[]]}}"#;
        let usual: Value = serde_json::from_str(text).unwrap();
        assert_eq!(parse(text).unwrap(), usual);
    }

    #[test]
    fn a_key_written_twice_is_named_wherever_it_lies() {
        for text in [
            r#"{"a": 1, "a": 1}"#,
            r#"{"b": [{"a": 1, "c": 2, "a": 3}]}"#,
        ] {
            let told = parse(text).unwrap_err().to_string();
            assert!(told.contains("`a` is written twice"), "{told}");
        }
    }
}
