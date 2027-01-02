//! Строение проекта без работы человека: та же запись, что в файле, но слова, пути, свой код и таблицы заменены заглушками той же длины, а
//! нарисованное, снятое и сыгранное — условным. По ней видно, из чего собран монтаж и какие ручки в нём повёрнуты, а чей он, о чём и что в
//! нём показано — нет.
//!
//! Проходит только названное ([`fields`]): нового поля в строении не будет, пока о нём не решили. Строка и в разрешённом поле скрыта, если
//! это не слово самой программы: слова перечислений узнаёт serde, остальные перечислены там же.
mod fields;
mod stand_ins;
#[cfg(test)]
mod tests;

use super::{
    error::WriteError,
    marks::WorkMarks,
    schema::{FORMAT_NAME, FORMAT_VERSION, FileEnvelope},
    write::project_file,
};
use crate::model::{project::Project, repaint::Shade};
use property::Id;
use serde::ser::{self, Error as _, Serialize};
use serde_json::{Map, Value};
use std::{cell::RefCell, fmt};

/// Числа, записанные буквами: их место занимают нули, чтобы запись по-прежнему читалась.
const NUMBERS_IN_LETTERS: &[(&str, &str)] =
    &[("LutStageFile", "colors"), ("InstrumentFile", "state")];
/// Имена, по которым одна запись находит другую. Каждое получает новое, со своим номером: одинаковые остаются одинаковыми, а разные —
/// разными. Таблица цвета и копия эффекта названы отпечатком своего содержимого, а он узнаёт его не хуже имени.
const NAMED_ANEW: &[(&str, &str, &str)] = &[
    ("TableEntryFile", "columns", "column"),
    ("ChartFile", "names", "column"),
    ("ChartFile", "values", "column"),
    ("LutFile", "id", "table"),
    ("EffectKindFile", "table", "table"),
    ("EffectCopyFile", "id", "copy"),
    ("EffectKindFile", "copy", "copy"),
];

/// Что встаёт на место буквы. Байт у замены столько же: части текста и слова помнят своё место в байтах.
fn hidden(letter: char) -> char {
    match letter.len_utf8() {
        _ if letter.is_whitespace() => letter,
        1 => 'x',
        2 => '¤',
        3 => '□',
        _ => '𝗑',
    }
}

/// Откуда в проекте берётся случайность.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seed {
    /// Место в записи: `tracks.0.clips.3.particles.values.seed`.
    pub place: String,
    pub value: String,
}

/// Строение проекта и всё, от чего зависят случайные числа.
#[derive(Clone, Debug, PartialEq)]
pub struct Blanked {
    pub text: Vec<u8>,
    pub seeds: Vec<Seed>,
}

/// Записывает монтаж без слов человека. Личности проекта и веток здесь тоже нет.
pub fn blank(document: &Project) -> Result<Blanked, WriteError> {
    let envelope = FileEnvelope {
        format: FORMAT_NAME.to_owned(),
        version: FORMAT_VERSION,
        identity: None,
        view: None,
        marks: WorkMarks::default(),
        copy: None,
        project: project_file(document, None),
        variants: None,
        physics_left_at: Vec::new(),
    };
    let blanked = envelope
        .serialize(Blanking::of(&RefCell::default(), ""))
        .map_err(|error| WriteError::not_serializable(serde_json::Error::custom(error)))?;
    let mut seeds = Vec::new();
    find_seeds(&blanked["project"], &mut Vec::new(), &mut seeds);
    Ok(Blanked {
        text: serde_json::to_vec_pretty(&blanked).map_err(WriteError::not_serializable)?,
        seeds,
    })
}

fn find_seeds(value: &Value, place: &mut Vec<String>, seeds: &mut Vec<Seed>) {
    let mut inside = |name: String, value: &Value| {
        place.push(name);
        let is_seed = place.last().is_some_and(|name| name == "seed");
        if is_seed && !value.is_object() && !value.is_array() {
            seeds.push(Seed {
                place: place.join("."),
                value: value.to_string(),
            });
        } else {
            find_seeds(value, place, seeds);
        }
        place.pop();
    };
    match value {
        Value::Array(list) => {
            let each = list.iter().enumerate();
            each.for_each(|(number, value)| inside(number.to_string(), value));
        }
        Value::Object(table) => {
            let each = table.iter();
            each.for_each(|(name, value)| inside(name.clone(), value));
        }
        _ => {}
    }
}

/// Слово программы, а не человека: короткое и из букв, которыми пишут ключи.
fn is_a_key(text: &str) -> bool {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "_-.:".contains(letter);
    text.len() <= 64 && text.chars().all(is_plain)
}

/// Встреченные имена и слово, которым их зовут теперь: место среди таких же и есть новый номер.
type Renamed = RefCell<Vec<(&'static str, String)>>;

/// Собирает запись деревом и по дороге скрывает строки. Помнит, в каком поле какой записи стоит.
#[derive(Clone, Copy)]
struct Blanking<'a> {
    renamed: &'a Renamed,
    record: &'static str,
    field: &'static str,
    /// Внутри таблицы ручек.
    is_among_knobs: bool,
}

impl<'a> Blanking<'a> {
    fn told(self, text: &str) -> String {
        let (record, field) = (self.record, self.field);
        let is_ours = self.is_among_knobs || fields::is_own_word(record, field);
        if is_ours && is_a_key(text) {
            return self.own_word(text);
        }
        if stand_ins::reads_the_text(record, field) {
            return text.to_owned();
        }
        let mut anew = NAMED_ANEW.iter();
        let anew = anew.find(|(known, name, _)| (*known, *name) == (record, field));
        if let Some((_, _, word)) = anew.filter(|_| !text.is_empty()) {
            return self.renamed(word, text);
        }
        if NUMBERS_IN_LETTERS.contains(&(record, field)) {
            return "A".repeat(text.len());
        }
        text.chars().map(hidden).collect()
    }

    /// Слово программы, каким оно встанет в строение. Ручка перекраски названа самим цветом рисунка, поэтому получает цвет-номер.
    fn own_word(self, word: &str) -> String {
        if Id::new(word).and_then(Shade::from_id).is_none() {
            return word.to_owned();
        }
        let number = self.number_of("paint", word) as u32;
        let [_, parts @ ..] = number.to_be_bytes();
        Shade(parts)
            .id()
            .map_or_else(String::new, |id| id.to_string())
    }

    fn renamed(self, word: &'static str, text: &str) -> String {
        format!("{word} {}", self.number_of(word, text))
    }

    /// Который это по счёту среди имён того же рода. Одинаковые имена — один номер.
    fn number_of(self, word: &'static str, text: &str) -> usize {
        let mut renamed = self.renamed.borrow_mut();
        if !renamed.iter().any(|own| own.0 == word && own.1 == text) {
            renamed.push((word, text.to_owned()));
        }
        let mut alike = renamed.iter().filter(|own| own.0 == word);
        alike.position(|own| own.1 == text).unwrap_or_default() + 1
    }

    fn of(renamed: &'a Renamed, record: &'static str) -> Self {
        Self {
            renamed,
            record,
            field: "",
            is_among_knobs: false,
        }
    }

    fn list(self, length: Option<usize>) -> List<'a> {
        List {
            inside: self,
            items: Vec::with_capacity(length.unwrap_or_default()),
            named: None,
        }
    }

    /// Таблица, ключи которой — не поля записи.
    fn table(self) -> Table<'a> {
        let is_among_knobs = self.is_among_knobs || fields::is_knob_table(self.field);
        let inside = Self {
            is_among_knobs,
            ..self
        };
        Table {
            are_keys_ours: is_among_knobs || fields::keeps_keys(self.field),
            ..Table::of(inside, Keys::Given)
        }
    }
}

#[derive(Debug)]
struct Unwritable(String);

impl fmt::Display for Unwritable {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0)
    }
}

impl std::error::Error for Unwritable {}

impl ser::Error for Unwritable {
    fn custom<T: fmt::Display>(told: T) -> Self {
        Self(told.to_string())
    }
}

/// `{"вид": …}` — так serde пишет вариант со значением.
fn under(name: Option<&'static str>, value: Value) -> Value {
    match name {
        Some(name) => Value::Object(Map::from_iter([(name.to_owned(), value)])),
        None => value,
    }
}

struct List<'a> {
    inside: Blanking<'a>,
    items: Vec<Value>,
    named: Option<&'static str>,
}

impl List<'_> {
    fn put(&mut self, value: &(impl Serialize + ?Sized)) -> Result<(), Unwritable> {
        self.items.push(value.serialize(self.inside)?);
        Ok(())
    }

    fn done(self) -> Value {
        under(self.named, Value::Array(self.items))
    }
}

/// Что за имена стоят у значений таблицы.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keys {
    /// Поля записи: их назвала программа.
    Fields,
    /// Имена, которые мог дать и человек.
    Given,
}

struct Table<'a> {
    keys: Keys,
    /// Имена раздаёт программа: по ним строение и читают.
    are_keys_ours: bool,
    inside: Blanking<'a>,
    items: Map<String, Value>,
    /// Ключ, значение которого ещё не пришло.
    key: String,
    named: Option<&'static str>,
}

impl<'a> Table<'a> {
    fn of(inside: Blanking<'a>, keys: Keys) -> Self {
        Self {
            keys,
            are_keys_ours: false,
            inside,
            items: Map::new(),
            key: String::new(),
            named: None,
        }
    }

    fn of_record(record: &'static str, around: Blanking<'a>) -> Self {
        Self::of(Blanking::of(around.renamed, record), Keys::Fields)
    }

    fn put_field(
        &mut self,
        field: &'static str,
        value: &(impl Serialize + ?Sized),
    ) -> Result<(), Unwritable> {
        let record = self.inside.record;
        if fields::shown(record, field).is_none() {
            return Ok(());
        }
        let inside = Blanking {
            field,
            ..self.inside
        };
        let value = stand_ins::replaced(record, field, value.serialize(inside)?);
        self.items.insert(field.to_owned(), value);
        Ok(())
    }

    fn done(mut self) -> Result<Value, Unwritable> {
        if self.inside.record == "ClipFile"
            && let Some(detail) = stand_ins::drawn_detail(&self.items)
        {
            self.items = detail.map_err(ser::Error::custom)?;
        }
        // Копия есть у эффекта, который лежал папкой: имя такому мог дать человек. Который это, видно и по копии.
        if self.items.get("copy").is_some_and(Value::is_string)
            && let Some(Value::String(name)) = self.items.get_mut("effect")
        {
            *name = name.chars().map(hidden).collect();
        }
        Ok(under(self.named, Value::Object(self.items)))
    }
}

macro_rules! as_it_is {
    ($($name:ident: $kind:ty),*) => {$(
        fn $name(self, value: $kind) -> Result<Value, Unwritable> {
            Ok(Value::from(value))
        }
    )*};
}

impl<'a> ser::Serializer for Blanking<'a> {
    type Ok = Value;
    type Error = Unwritable;
    type SerializeSeq = List<'a>;
    type SerializeTuple = List<'a>;
    type SerializeTupleStruct = List<'a>;
    type SerializeTupleVariant = List<'a>;
    type SerializeMap = Table<'a>;
    type SerializeStruct = Table<'a>;
    type SerializeStructVariant = Table<'a>;

    as_it_is!(serialize_bool: bool, serialize_i8: i8, serialize_i16: i16, serialize_i32: i32, serialize_i64: i64);
    as_it_is!(serialize_u8: u8, serialize_u16: u16, serialize_u32: u32, serialize_u64: u64);
    as_it_is!(serialize_f32: f32, serialize_f64: f64);

    fn serialize_char(self, letter: char) -> Result<Value, Unwritable> {
        self.serialize_str(letter.encode_utf8(&mut [0; 4]))
    }

    fn serialize_str(self, text: &str) -> Result<Value, Unwritable> {
        Ok(Value::String(self.told(text)))
    }

    fn serialize_bytes(self, bytes: &[u8]) -> Result<Value, Unwritable> {
        Ok(Value::Array(vec![Value::from(0); bytes.len()]))
    }

    fn serialize_none(self) -> Result<Value, Unwritable> {
        Ok(Value::Null)
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Value, Unwritable> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Value, Unwritable> {
        Ok(Value::Null)
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<Value, Unwritable> {
        Ok(Value::Null)
    }

    /// Слово перечисления придумала программа.
    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        word: &'static str,
    ) -> Result<Value, Unwritable> {
        Ok(Value::from(word))
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<Value, Unwritable> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        word: &'static str,
        value: &T,
    ) -> Result<Value, Unwritable> {
        Ok(under(Some(word), value.serialize(self)?))
    }

    fn serialize_seq(self, length: Option<usize>) -> Result<List<'a>, Unwritable> {
        Ok(self.list(length))
    }

    fn serialize_tuple(self, length: usize) -> Result<List<'a>, Unwritable> {
        Ok(self.list(Some(length)))
    }

    fn serialize_tuple_struct(
        self,
        _: &'static str,
        length: usize,
    ) -> Result<List<'a>, Unwritable> {
        Ok(self.list(Some(length)))
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        word: &'static str,
        length: usize,
    ) -> Result<List<'a>, Unwritable> {
        Ok(List {
            named: Some(word),
            ..self.list(Some(length))
        })
    }

    /// Записи, в которую вложена другая, serde длины не называет: её ключи — поля.
    fn serialize_map(self, length: Option<usize>) -> Result<Table<'a>, Unwritable> {
        Ok(match length {
            Some(_) => self.table(),
            None => Table::of_record(fields::flattened(self.record, self.field), self),
        })
    }

    fn serialize_struct(self, record: &'static str, _: usize) -> Result<Table<'a>, Unwritable> {
        Ok(Table::of_record(record, self))
    }

    fn serialize_struct_variant(
        self,
        record: &'static str,
        _: u32,
        word: &'static str,
        _: usize,
    ) -> Result<Table<'a>, Unwritable> {
        Ok(Table {
            named: Some(word),
            ..Table::of_record(record, self)
        })
    }
}

macro_rules! lists {
    ($($kind:ident :: $put:ident),*) => {$(
        impl ser::$kind for List<'_> {
            type Ok = Value;
            type Error = Unwritable;

            fn $put<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Unwritable> {
                self.put(value)
            }

            fn end(self) -> Result<Value, Unwritable> {
                Ok(self.done())
            }
        }
    )*};
}
lists!(
    SerializeSeq::serialize_element,
    SerializeTuple::serialize_element,
    SerializeTupleStruct::serialize_field,
    SerializeTupleVariant::serialize_field
);

macro_rules! tables {
    ($($kind:ident),*) => {$(
        impl ser::$kind for Table<'_> {
            type Ok = Value;
            type Error = Unwritable;

            fn serialize_field<T: Serialize + ?Sized>(
                &mut self,
                field: &'static str,
                value: &T,
            ) -> Result<(), Unwritable> {
                self.put_field(field, value)
            }

            fn end(self) -> Result<Value, Unwritable> {
                self.done()
            }
        }
    )*};
}
tables!(SerializeStruct, SerializeStructVariant);

impl ser::SerializeMap for Table<'_> {
    type Ok = Value;
    type Error = Unwritable;

    /// Ключ таблицы ручек остаётся. У остальных таблиц ключи — имена файлов и ручек человека: их место занимает порядковый номер.
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Unwritable> {
        let key = match serde_json::to_value(key).map_err(ser::Error::custom)? {
            Value::String(key) => key,
            // Номер объекта: имени в нём нет.
            number => {
                self.key = number.to_string();
                return Ok(());
            }
        };
        let is_kept = match self.keys {
            Keys::Fields => true,
            Keys::Given => self.are_keys_ours && is_a_key(&key),
        };
        self.key = if is_kept {
            self.inside.own_word(&key)
        } else {
            (self.items.len() + 1).to_string()
        };
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Unwritable> {
        let key = std::mem::take(&mut self.key);
        if self.keys == Keys::Fields {
            let record = self.inside.record;
            if let Some(field) = fields::shown(record, &key) {
                return self.put_field(field, value);
            }
            // Среди полей этой записи стоят и ручки. Слов среди них не бывает: встретится — будет скрыто.
            if record != fields::WITH_KNOBS_INSIDE || !is_a_key(&key) {
                return Ok(());
            }
        }
        self.items.insert(key, value.serialize(self.inside)?);
        Ok(())
    }

    fn end(self) -> Result<Value, Unwritable> {
        self.done()
    }
}
