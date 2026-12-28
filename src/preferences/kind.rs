//! Какого вида бывает значение настройки. Узнают это у самого типа поля: разбор `serde` называет, чего он ждёт, — да или
//! нет, число, слово и из каких слов выбирать. Поэтому второго списка слов рядом с перечислением не бывает.
use serde::{
    de::{
        DeserializeOwned, DeserializeSeed, Deserializer, EnumAccess, Error, IntoDeserializer,
        MapAccess, SeqAccess, VariantAccess, Visitor,
    },
    forward_to_deserialize_any,
};
use serde_json::{Value, json};
use std::{cell::RefCell, fmt};

/// Вид значения.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Flag,
    /// Целое число. `true` — отрицательным не бывает.
    Whole {
        is_unsigned: bool,
    },
    Number,
    Text,
    /// Одно из слов. Рядом с некоторыми едет уточнение: `{"processor": "libx264"}`.
    OneOf(Vec<(&'static str, Option<Self>)>),
    /// Список. `length` — если он всегда одной длины.
    List {
        of: Box<Self>,
        length: Option<usize>,
    },
    Table(Vec<(&'static str, Self)>),
    /// Может и не быть: тогда решает программа.
    Maybe(Box<Self>),
    /// Тип о себе не рассказал.
    Unknown,
}

/// Больше вариантов и полей у одной настройки не смотрят: список в сотню строк человеку уже не выбор.
const MOST_TURNS: usize = 100;

impl Kind {
    /// Чего ждёт разбор этого типа. За один проход тип показывает одно поле или один вариант, поэтому проходов столько,
    /// сколько их у него.
    pub fn of<T: DeserializeOwned>() -> Self {
        let look = |turn| {
            let found = RefCell::new(Self::Unknown);
            // Разбирать нечего: удача здесь значила бы лишь то, что тип ничего и не ждёт.
            drop(T::deserialize(Probe {
                found: &found,
                turn,
            }));
            found.into_inner()
        };
        let first = look(0);
        (1..first.turns().min(MOST_TURNS)).fold(first, |known, turn| known.joined(look(turn)))
    }

    /// Сколько проходов нужно, чтобы увидеть всё.
    fn turns(&self) -> usize {
        match self {
            Self::OneOf(words) => words.len(),
            Self::Table(fields) => fields.len(),
            Self::List { of, .. } | Self::Maybe(of) => of.turns(),
            _ => 1,
        }
    }

    /// Складывает увиденное в разные проходы.
    fn joined(self, other: Self) -> Self {
        match (self, other) {
            (Self::OneOf(own), Self::OneOf(theirs)) => {
                let pairs = own.into_iter().zip(theirs);
                Self::OneOf(
                    pairs
                        .map(|((word, own), (_, theirs))| (word, own.or(theirs)))
                        .collect(),
                )
            }
            (Self::Table(own), Self::Table(theirs)) => {
                let pairs = own.into_iter().zip(theirs);
                let fields = pairs.map(|((name, own), (_, theirs))| (name, own.or_known(theirs)));
                Self::Table(fields.collect())
            }
            (Self::List { of, length }, Self::List { of: other, .. }) => Self::List {
                of: Box::new(of.joined(*other)),
                length,
            },
            (Self::Maybe(own), Self::Maybe(other)) => Self::Maybe(Box::new(own.joined(*other))),
            (own, other) => own.or_known(other),
        }
    }

    fn or_known(self, other: Self) -> Self {
        if self == Self::Unknown { other } else { self }
    }

    /// То же схемой JSON: на этом языке ядро описывает и входы всех просьб.
    pub fn schema(&self) -> Value {
        match self {
            Self::Flag => json!({ "type": "boolean" }),
            Self::Whole { is_unsigned: true } => json!({ "type": "integer", "minimum": 0 }),
            Self::Whole { .. } => json!({ "type": "integer" }),
            Self::Number => json!({ "type": "number" }),
            Self::Text => json!({ "type": "string" }),
            Self::OneOf(words) => schema_of_words(words),
            Self::List { of, length } => {
                let mut list = json!({ "type": "array", "items": of.schema() });
                if let Some(length) = length {
                    list["minItems"] = (*length).into();
                    list["maxItems"] = (*length).into();
                }
                list
            }
            Self::Table(fields) => {
                let fields = fields.iter();
                let fields = fields.map(|(name, kind)| ((*name).to_owned(), kind.schema()));
                json!({
                    "type": "object",
                    "properties": fields.collect::<serde_json::Map<_, _>>(),
                    "additionalProperties": false,
                })
            }
            Self::Maybe(of) => json!({ "anyOf": [of.schema(), { "type": "null" }] }),
            Self::Unknown => json!({}),
        }
    }
}

fn schema_of_words(words: &[(&'static str, Option<Kind>)]) -> Value {
    let plain = words.iter().filter(|(_, carried)| carried.is_none());
    let plain: Vec<_> = plain.map(|(word, _)| *word).collect();
    if plain.len() == words.len() {
        return json!({ "enum": plain });
    }
    let mut choices = Vec::new();
    if !plain.is_empty() {
        choices.push(json!({ "enum": plain }));
    }
    for (word, carried) in words {
        if let Some(carried) = carried {
            choices.push(json!({
                "type": "object",
                "properties": { *word: carried.schema() },
                "required": [word],
                "additionalProperties": false,
            }));
        }
    }
    json!({ "anyOf": choices })
}

/// Разбор остановлен: всё, что хотели узнать, уже записано.
#[derive(Debug)]
struct Seen;

impl fmt::Display for Seen {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("the kind of this value is known now")
    }
}

impl std::error::Error for Seen {}

impl Error for Seen {
    fn custom<T: fmt::Display>(_: T) -> Self {
        Self
    }
}

/// Вместо данных у него вопрос: что вы хотели бы прочитать?
struct Probe<'a> {
    found: &'a RefCell<Kind>,
    /// Которое поле или который вариант смотрят в этот раз.
    turn: usize,
}

impl Probe<'_> {
    fn saw<T>(&self, kind: Kind) -> Result<T, Seen> {
        *self.found.borrow_mut() = kind;
        Err(Seen)
    }

    /// Вид того, что лежит глубже.
    fn inside(&self, look: impl FnOnce(Probe<'_>)) -> Kind {
        let found = RefCell::new(Kind::Unknown);
        look(Probe {
            found: &found,
            turn: self.turn,
        });
        found.into_inner()
    }

    fn list<'de, V: Visitor<'de>>(
        self,
        length: Option<usize>,
        visitor: V,
    ) -> Result<V::Value, Seen> {
        let of = self.inside(|probe| drop(visitor.visit_seq(Element(probe))));
        self.saw(Kind::List {
            of: Box::new(of),
            length,
        })
    }
}

macro_rules! plain_kinds {
    ($($method:ident => $kind:expr;)*) => {$(
        fn $method<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Seen> {
            self.saw($kind)
        }
    )*};
}

const SIGNED: Kind = Kind::Whole { is_unsigned: false };
const UNSIGNED: Kind = Kind::Whole { is_unsigned: true };

impl<'de> Deserializer<'de> for Probe<'_> {
    type Error = Seen;

    plain_kinds! {
        deserialize_any => Kind::Unknown;
        deserialize_bool => Kind::Flag;
        deserialize_i8 => SIGNED;
        deserialize_i16 => SIGNED;
        deserialize_i32 => SIGNED;
        deserialize_i64 => SIGNED;
        deserialize_u8 => UNSIGNED;
        deserialize_u16 => UNSIGNED;
        deserialize_u32 => UNSIGNED;
        deserialize_u64 => UNSIGNED;
        deserialize_f32 => Kind::Number;
        deserialize_f64 => Kind::Number;
        deserialize_str => Kind::Text;
        deserialize_string => Kind::Text;
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Seen> {
        let of = self.inside(|probe| drop(visitor.visit_some(probe)));
        self.saw(Kind::Maybe(Box::new(of)))
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Seen> {
        self.list(None, visitor)
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        length: usize,
        visitor: V,
    ) -> Result<V::Value, Seen> {
        self.list(Some(length), visitor)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        names: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Seen> {
        let turn = self.turn;
        let kind = self.inside(|probe| {
            if let Some(name) = names.get(turn) {
                drop(visitor.visit_map(OneField { name, probe }));
            }
        });
        let fields = names.iter().enumerate();
        self.saw(Kind::Table(
            fields
                .map(|(place, name)| {
                    let is_seen = place == turn;
                    let seen = is_seen.then(|| kind.clone());
                    (*name, seen.unwrap_or(Kind::Unknown))
                })
                .collect(),
        ))
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        words: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Seen> {
        let turn = self.turn;
        let kind = self.inside(|probe| {
            if let Some(word) = words.get(turn) {
                drop(visitor.visit_enum(OneWord { word, probe }));
            }
        });
        let words = words.iter().enumerate();
        self.saw(Kind::OneOf(
            words
                .map(|(place, word)| {
                    // Простое слово ничего с собой не везёт, и увидеть у него нечего.
                    let carries = place == turn && kind != Kind::Unknown;
                    (*word, carries.then(|| kind.clone()))
                })
                .collect(),
        ))
    }

    forward_to_deserialize_any! {
        i128 u128 char bytes byte_buf unit unit_struct newtype_struct tuple_struct map identifier ignored_any
    }
}

/// Список, у которого спрашивают вид первого элемента.
struct Element<'a>(Probe<'a>);

impl<'de> SeqAccess<'de> for Element<'_> {
    type Error = Seen;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Seen> {
        let Probe { found, turn } = self.0;
        seed.deserialize(Probe { found, turn }).map(Some)
    }
}

/// Таблица с одним полем: тем, о котором спрашивают сейчас.
struct OneField<'a> {
    name: &'static str,
    probe: Probe<'a>,
}

impl<'de> MapAccess<'de> for OneField<'_> {
    type Error = Seen;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Seen> {
        seed.deserialize(self.name.into_deserializer()).map(Some)
    }

    fn next_value_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Seen> {
        let Probe { found, turn } = self.probe;
        seed.deserialize(Probe { found, turn })
    }
}

/// Одно слово перечисления и вопрос, что оно везёт с собой.
struct OneWord<'a> {
    word: &'static str,
    probe: Probe<'a>,
}

impl<'a, 'de> EnumAccess<'de> for OneWord<'a> {
    type Error = Seen;
    type Variant = Probe<'a>;

    fn variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<(T::Value, Probe<'a>), Seen> {
        let word = seed.deserialize(self.word.into_deserializer())?;
        Ok((word, self.probe))
    }
}

impl<'de> VariantAccess<'de> for Probe<'_> {
    type Error = Seen;

    fn unit_variant(self) -> Result<(), Seen> {
        Err(Seen)
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Seen> {
        seed.deserialize(self)
    }

    fn tuple_variant<V: Visitor<'de>>(self, length: usize, visitor: V) -> Result<V::Value, Seen> {
        self.deserialize_tuple(length, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        names: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Seen> {
        self.deserialize_struct("", names, visitor)
    }
}

/// Подходит ли значение типу. Почему нет, здесь не говорят: слова разбора повторили бы присланное.
pub fn fits<T: DeserializeOwned>(value: &Value) -> bool {
    T::deserialize(value).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    #[serde(rename_all = "kebab-case")]
    #[expect(dead_code, reason = "нужны только имена")]
    enum Choice {
        FirstOne,
        Named(String),
    }

    #[derive(Deserialize)]
    #[expect(dead_code, reason = "нужны только имена")]
    struct Zone {
        name: String,
        left: f32,
        place: Option<std::path::PathBuf>,
    }

    #[test]
    fn a_type_tells_its_own_kind_and_words() {
        assert_eq!(Kind::of::<bool>(), Kind::Flag);
        assert_eq!(Kind::of::<u8>(), UNSIGNED);
        let maybe = Kind::Maybe(Box::new(Kind::Number));
        assert_eq!(Kind::of::<Option<f32>>(), maybe);
        let words = vec![("first-one", None), ("named", Some(Kind::Text))];
        assert_eq!(Kind::of::<Choice>(), Kind::OneOf(words));
        let pairs = Kind::of::<Vec<[u32; 2]>>().schema();
        assert_eq!(pairs["items"]["maxItems"], 2);
        let zones = Kind::of::<Vec<Zone>>().schema();
        let fields = &zones["items"]["properties"];
        assert_eq!(fields["name"]["type"], "string");
        assert_eq!(fields["left"]["type"], "number");
        assert_eq!(fields["place"]["anyOf"][0]["type"], "string");
    }

    #[test]
    fn a_value_of_another_kind_does_not_fit() {
        assert!(fits::<Choice>(&json!("first-one")) && fits::<Choice>(&json!({"named": "x"})));
        assert!(!fits::<Choice>(&json!("second")) && !fits::<Choice>(&json!(3)));
        // Целое годится там, где ждут дробь, а обратно — нет.
        assert!(fits::<f32>(&json!(5)) && !fits::<u32>(&json!(0.5)));
    }
}
