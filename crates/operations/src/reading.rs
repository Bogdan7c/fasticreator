//! Сборка типа из разобранного JSON с точным местом ошибки.
//!
//! `serde_json::from_value` говорит, что не так, но не говорит где. Клиенту нужны номер команды и поле, поэтому здесь
//! свой обход значения: каждый уровень дописывает к отказу своё имя.
use crate::{fault::Fault, reasons};
use protocol::RefusalCode;
use serde::{
    Deserialize,
    de::{
        DeserializeSeed, Deserializer, EnumAccess, IntoDeserializer, MapAccess, SeqAccess,
        VariantAccess, Visitor, value::StrDeserializer,
    },
    forward_to_deserialize_any,
};
use serde_json::{Map, Value};

/// Собирает вариант перечисления, имя которого пришло отдельно от его полей. В путь к полю имя не попадает.
pub(crate) fn read_variant<'de, T: Deserialize<'de>>(
    name: &'de str,
    fields: &'de Value,
) -> Result<T, Fault> {
    T::deserialize(Named { name, fields })
}

struct Named<'de> {
    name: &'de str,
    fields: &'de Value,
}

impl<'de> Deserializer<'de> for Named<'de> {
    type Error = Fault;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
        visitor.visit_enum(Variant {
            name: self.name,
            inside: Some(self.fields),
            is_a_step: false,
        })
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit unit_struct
        newtype_struct seq tuple tuple_struct map struct enum identifier ignored_any
    }
}

#[derive(Clone, Copy)]
struct Reader<'de>(&'de Value);

impl<'de> Reader<'de> {
    fn list(self) -> Result<&'de [Value], Fault> {
        let list = self.0.as_array().map(Vec::as_slice);
        list.ok_or_else(|| Fault::wrong_type("array", self.0))
    }

    fn table(self) -> Result<&'de Map<String, Value>, Fault> {
        let table = self.0.as_object();
        table.ok_or_else(|| Fault::wrong_type("object", self.0))
    }

    fn text(self) -> Result<&'de str, Fault> {
        let text = self.0.as_str();
        text.ok_or_else(|| Fault::wrong_type("string", self.0))
    }
}

/// Дробные числа и флаги: вид проверяется до посетителя, чтобы отказ назвал его одним словом.
macro_rules! plain {
    ($expected:literal, $fits:ident: $($method:ident)+) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
            if self.0.$fits() {
                self.deserialize_any(visitor)
            } else {
                Err(Fault::wrong_type($expected, self.0))
            }
        }
    )+};
}

/// Целые числа. Целым считается и «5.0»: так пишут JSON многие языки, и для схемы это то же число.
macro_rules! whole {
    ($($method:ident: $type:ty),+ $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
            let number = whole_of(self.0).ok_or_else(|| Fault::wrong_type("integer", self.0))?;
            let limits = i128::from(<$type>::MIN)..=i128::from(<$type>::MAX);
            let far = || {
                let far = Fault::with_code(RefusalCode::OutOfRange, reasons::VALUE_OUT_OF_RANGE);
                far.with("least", <$type>::MIN).with("most", <$type>::MAX)
            };
            if !limits.contains(&number) {
                return Err(far());
            }
            match u64::try_from(number) {
                Ok(number) => visitor.visit_u64(number),
                Err(_) => visitor.visit_i64(i64::try_from(number).map_err(|_| far())?),
            }
        }
    )+};
}

impl<'de> Deserializer<'de> for Reader<'de> {
    type Error = Fault;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
        match self.0 {
            Value::Null => visitor.visit_unit(),
            Value::Bool(flag) => visitor.visit_bool(*flag),
            Value::Number(number) => match (number.as_u64(), number.as_i64(), number.as_f64()) {
                (Some(whole), _, _) => visitor.visit_u64(whole),
                (_, Some(whole), _) => visitor.visit_i64(whole),
                (_, _, Some(number)) => visitor.visit_f64(number),
                _ => Err(Fault::unreadable("number")),
            },
            Value::String(text) => visitor.visit_borrowed_str(text),
            Value::Array(list) => visitor.visit_seq(Items { list, next: 0 }),
            Value::Object(table) => visitor.visit_map(Fields {
                rest: table.iter(),
                current: None,
            }),
        }
    }

    plain!("boolean", is_boolean: deserialize_bool);
    whole!(deserialize_i8: i8, deserialize_i16: i16, deserialize_i32: i32, deserialize_i64: i64,
        deserialize_u8: u8, deserialize_u16: u16, deserialize_u32: u32, deserialize_u64: u64);
    plain!("number", is_number: deserialize_f32 deserialize_f64);

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
        visitor.visit_borrowed_str(self.text()?)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
        self.deserialize_str(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
        if self.0.is_null() {
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Fault> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
        let list = self.list()?;
        visitor.visit_seq(Items { list, next: 0 })
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        length: usize,
        visitor: V,
    ) -> Result<V::Value, Fault> {
        let list = self.list()?;
        if list.len() != length {
            let fault = Fault::new(crate::reasons::VALUE_WRONG_LENGTH);
            return Err(fault.with("got", list.len()).with("expected", length));
        }
        visitor.visit_seq(Items { list, next: 0 })
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
        self.table()?;
        self.deserialize_any(visitor)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Fault> {
        self.deserialize_map(visitor)
    }

    /// Вариант — строка, а с данными внутри — объект с единственным ключом.
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Fault> {
        match self.0 {
            Value::String(name) => visitor.visit_enum(Variant {
                name,
                inside: None,
                is_a_step: true,
            }),
            Value::Object(table) => {
                let mut entries = table.iter();
                match (entries.next(), entries.next()) {
                    (Some((name, inside)), None) => visitor.visit_enum(Variant {
                        name,
                        inside: Some(inside),
                        is_a_step: true,
                    }),
                    _ => Err(Fault::unreadable("object with one key")),
                }
            }
            other => Err(Fault::wrong_type("string or object", other)),
        }
    }

    forward_to_deserialize_any! {
        i128 u128 char bytes byte_buf unit unit_struct tuple_struct identifier ignored_any
    }
}

/// Целое число, как бы его ни записали.
fn whole_of(value: &Value) -> Option<i128> {
    let whole = value.as_i64().map(i128::from);
    let whole = whole.or_else(|| value.as_u64().map(i128::from));
    whole.or_else(|| {
        let number = value.as_f64().filter(|number| number.fract() == 0.0)?;
        // Дальше предела `i128` преобразование прижимает к краю: в любой из целых типов такое всё равно не войдёт.
        Some(number as i128)
    })
}

struct Items<'de> {
    list: &'de [Value],
    next: usize,
}

impl<'de> SeqAccess<'de> for Items<'de> {
    type Error = Fault;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Fault> {
        let index = self.next;
        let Some(item) = self.list.get(index) else {
            return Ok(None);
        };
        self.next += 1;
        let item = seed.deserialize(Reader(item));
        item.map(Some).map_err(|fault| fault.at_item(index))
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.list.len() - self.next)
    }
}

struct Fields<'de> {
    rest: serde_json::map::Iter<'de>,
    current: Option<(&'de str, &'de Value)>,
}

impl<'de> MapAccess<'de> for Fields<'de> {
    type Error = Fault;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Fault> {
        let Some((name, value)) = self.rest.next() else {
            return Ok(None);
        };
        self.current = Some((name, value));
        let name: StrDeserializer<'de, Fault> = name.as_str().into_deserializer();
        seed.deserialize(name).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Fault> {
        // serde спрашивает значение только после имени.
        let (name, value) = self.current.take().ok_or(Fault::unreadable("object"))?;
        let value = seed.deserialize(Reader(value));
        value.map_err(|fault| fault.inside(name))
    }
}

struct Variant<'de> {
    name: &'de str,
    inside: Option<&'de Value>,
    /// Имя варианта — ещё и шаг пути к полю внутри него.
    is_a_step: bool,
}

impl<'de> EnumAccess<'de> for Variant<'de> {
    type Error = Fault;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Fault> {
        let name: StrDeserializer<'de, Fault> = self.name.into_deserializer();
        Ok((seed.deserialize(name)?, self))
    }
}

impl<'de> Variant<'de> {
    fn inside(self) -> Result<&'de Value, Fault> {
        let missing = || Fault::new(crate::reasons::FIELD_MISSING).inside(self.name);
        self.inside.ok_or_else(missing)
    }

    /// Дописывает к отказу имя варианта, если оно — шаг пути.
    fn placed<T>(name: &str, is_a_step: bool, read: Result<T, Fault>) -> Result<T, Fault> {
        read.map_err(|fault| if is_a_step { fault.inside(name) } else { fault })
    }
}

impl<'de> VariantAccess<'de> for Variant<'de> {
    type Error = Fault;

    fn unit_variant(self) -> Result<(), Fault> {
        match self.inside {
            None => Ok(()),
            Some(extra) => Err(Fault::wrong_type("null", extra).inside(self.name)),
        }
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Fault> {
        let (name, is_a_step) = (self.name, self.is_a_step);
        let value = seed.deserialize(Reader(self.inside()?));
        Self::placed(name, is_a_step, value)
    }

    fn tuple_variant<V: Visitor<'de>>(self, length: usize, visitor: V) -> Result<V::Value, Fault> {
        let (name, is_a_step) = (self.name, self.is_a_step);
        let value = Reader(self.inside()?).deserialize_tuple(length, visitor);
        Self::placed(name, is_a_step, value)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Fault> {
        let (name, is_a_step) = (self.name, self.is_a_step);
        let value = Reader(self.inside()?).deserialize_map(visitor);
        Self::placed(name, is_a_step, value)
    }
}
