//! Строение проекта без слов человека: та же запись, что в файле, но имена, тексты, пути, свой код и таблицы заменены
//! заглушками той же длины. По ней видно, из чего собран монтаж и какие числа в нём стоят, а чей он и о чём — нет.
//!
//! Скрывают по умолчанию: строка остаётся, только если это слово самой программы. Слова перечислений узнаёт serde, а имена
//! ручек, эффектов и меток видов перечислены в [`OWN_WORDS`]. Новое текстовое поле, о котором здесь забыли, будет скрыто.
use super::{
    error::WriteError,
    schema::{FORMAT_NAME, FORMAT_VERSION, FileEnvelope},
    write::project_file,
};
use crate::model::project::Project;
use serde::ser::{self, Error as _, Serialize};
use serde_json::{Map, Value};
use std::{cell::RefCell, fmt};

/// Поля, где строка — слово программы: ключ каталога, ручка, метка вида. Запись и поле.
const OWN_WORDS: &[(&str, &str)] = &[
    ("FileEnvelope", "format"),
    ("AnimatedParameterFile", "parameter"),
    ("ClipContentFile", "kind"),
    ("ClipContentFile", "shape"),
    ("TextDesignFile", "layers"),
    ("KnobValueFile", "form"),
    ("FormFile", "from"),
    ("FormFile", "to"),
    ("FormatFile", "id"),
    ("OwnPlaceFile", "format"),
    ("LookFile", "id"),
    ("OutsideKnobFile", "id"),
    ("TextKindFile", "kind"),
    ("EffectKindFile", "kind"),
    ("EffectKindFile", "effect"),
    ("EffectKindFile", "copy"),
    ("EffectKindFile", "input"),
    ("EffectKindFile", "table"),
    ("EffectCopyFile", "id"),
    ("LutFile", "id"),
    ("MotionKindFile", "kind"),
    ("LeadSourceFile", "from"),
    ("KnobFile", "owner"),
    ("KnobFile", "knob"),
    ("SteadyModeFile", "kind"),
    ("ParticlesFile", "preset"),
    ("SourceFile", "color_profile"),
    ("StyleFile", "blend_mode"),
    ("InstrumentFile", "provider"),
    ("InstrumentFile", "kind"),
    // У записи, вложенной прямо в другую (`flatten`), serde имени не называет.
    ("", "kind"),
    ("", "owner"),
    ("", "knob"),
    ("", "from"),
    ("", "input"),
    ("", "table"),
];
/// Таблицы ручек: ключи и выбранные слова в них — имена из описания эффекта, а не текст человека.
const KNOB_TABLES: &[&str] = &["values", "colors"];
/// Таблицы копий графики: ключи в них раздаёт программа, а значения — слова человека.
const KEYS_KEPT: &[&str] = &["words", "pictures"];
/// Числа, записанные буквами: их место занимают нули, чтобы запись по-прежнему читалась.
const NUMBERS_IN_LETTERS: &[(&str, &str)] =
    &[("LutStageFile", "colors"), ("InstrumentFile", "state")];

/// Ряды чисел строкой. Слов длиннее одной буквы в них нет: буквой отмечено, насколько числу верят.
const NUMBERS_IN_A_ROW: &[(&str, &str)] = &[("TrackedObjectFile", "path")];
/// Имена колонок: диаграмма ищет колонку по имени, поэтому одинаковые остаются одинаковыми, а разные — разными.
const COLUMNS: &[(&str, &str)] = &[
    ("TableEntryFile", "columns"),
    ("ChartFile", "names"),
    ("ChartFile", "values"),
];
/// Вырезанные силуэты — это картинка: их здесь нет вовсе.
const LEFT_OUT: &[(&str, &str)] = &[("", "fixes"), ("MaskFile", "fixes")];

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
        project: project_file(document, None),
        variants: None,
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

fn is_a_row_of_numbers(text: &str) -> bool {
    let mut parts = text.split([' ', ';']);
    parts.all(|part| part.len() == 1 || part.parse::<f64>().is_ok())
}

/// Собирает запись деревом и по дороге скрывает строки. Помнит, в каком поле какой записи стоит.
#[derive(Clone, Copy)]
struct Blanking<'a> {
    /// Встреченные имена колонок: место в списке и есть новое имя.
    columns: &'a RefCell<Vec<String>>,
    record: &'static str,
    field: &'static str,
    /// Внутри таблицы ручек.
    is_among_knobs: bool,
}

impl<'a> Blanking<'a> {
    fn told(self, text: &str) -> String {
        let place = (self.record, self.field);
        if (self.is_among_knobs || OWN_WORDS.contains(&place)) && is_a_key(text) {
            return text.to_owned();
        }
        if COLUMNS.contains(&place) && !text.is_empty() {
            let mut columns = self.columns.borrow_mut();
            let known = columns.iter().position(|column| column == text);
            let number = known.unwrap_or_else(|| {
                columns.push(text.to_owned());
                columns.len() - 1
            });
            return format!("column {}", number + 1);
        }
        if NUMBERS_IN_A_ROW.contains(&place) && is_a_row_of_numbers(text) {
            return text.to_owned();
        }
        if NUMBERS_IN_LETTERS.contains(&place) {
            return "A".repeat(text.len());
        }
        text.chars().map(hidden).collect()
    }

    fn of(columns: &'a RefCell<Vec<String>>, record: &'static str) -> Self {
        Self {
            columns,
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
        let is_among_knobs = self.is_among_knobs || KNOB_TABLES.contains(&self.field);
        let inside = Self {
            is_among_knobs,
            ..self
        };
        Table {
            are_keys_ours: is_among_knobs || KEYS_KEPT.contains(&self.field),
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
        Self::of(Blanking::of(around.columns, record), Keys::Fields)
    }

    fn put_field(
        &mut self,
        field: &'static str,
        value: &(impl Serialize + ?Sized),
    ) -> Result<(), Unwritable> {
        if LEFT_OUT.contains(&(self.inside.record, field)) {
            return Ok(());
        }
        let inside = Blanking {
            field,
            ..self.inside
        };
        self.items
            .insert(field.to_owned(), value.serialize(inside)?);
        Ok(())
    }

    fn done(mut self) -> Value {
        // Копия есть у эффекта, который лежал папкой: имя такому мог дать человек. Который это, видно и по копии.
        if self.items.get("copy").is_some_and(Value::is_string)
            && let Some(Value::String(name)) = self.items.get_mut("effect")
        {
            *name = name.chars().map(hidden).collect();
        }
        under(self.named, Value::Object(self.items))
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
            None => Table::of_record("", self),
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
                Ok(self.done())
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
            key
        } else {
            (self.items.len() + 1).to_string()
        };
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Unwritable> {
        let key = std::mem::take(&mut self.key);
        if self.keys == Keys::Fields {
            let known = OWN_WORDS.iter().chain(LEFT_OUT);
            let mut known = known
                .map(|(_, field)| *field)
                .chain(KNOB_TABLES.iter().copied());
            if let Some(field) = known.find(|field| *field == key) {
                return self.put_field(field, value);
            }
        }
        self.items.insert(key, value.serialize(self.inside)?);
        Ok(())
    }

    fn end(self) -> Result<Value, Unwritable> {
        Ok(self.done())
    }
}
