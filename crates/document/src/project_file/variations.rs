//! Документы, которые отличаются от данного одним полем.
//!
//! Нужны проверкам служб: служба обязана назвать всё, от чего зависит её ответ, и забытое видно только так — сменить что-то одно и сравнить ответы.
//! Списка полей здесь нет и быть не должно: забытое в нём поле молчало бы так же, как забытый вход. Имена спрашивают у самого формата, у serde: файл не
//! хранит того, что стоит по умолчанию, но читатель называет и такие поля.
//!
//! Чего так не увидеть: предмет, которого в документе нет вовсе (ни одного эффекта, ни одной маски), — такие виды названы ([`Variations::absent`]), — и пропущенные поля
//! внутри записей, у которых вид назван полем (`kind`). Такое кладут в проверяемый документ заранее.
use super::{
    read::decode,
    schema::FileEnvelope,
    write::{ProjectRecord, encode},
};
use crate::model::{ids::MediaId, project::Project};
use serde::{
    Deserialize as _, Deserializer,
    de::{
        DeserializeSeed, EnumAccess, IntoDeserializer as _, MapAccess, SeqAccess, VariantAccess,
        Visitor,
    },
    forward_to_deserialize_any,
};
use serde_json::{Error, Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Чем два документа отличаются.
mod changed;
pub use changed::{Changed, How, changed};

/// Документ, записанный как в файл проекта. Читают его каждый раз заново: копии одного документа делят счётчики, и правка первой меняла бы номера у второй.
#[derive(Debug, Clone)]
pub struct Variation {
    /// Какое поле и на что сменили: `/project/tracks/0/solo = true`. Пусто — ничего не меняли.
    pub field: String,
    record: Value,
    /// Где файлы источников лежали до перемены.
    former: Arc<BTreeMap<MediaId, String>>,
}

impl Variation {
    pub fn document(&self) -> Result<Project, String> {
        let mut document = read(&self.record)?;
        renew_bindings(&mut document, &self.former);
        Ok(document)
    }

    /// Тот же документ, открытый после перезапуска программы: ревизии файлов в нём начинаются сначала, и другой файл по ней не узнать.
    pub fn reopened(&self) -> Result<Project, String> {
        read(&self.record)
    }
}

/// Чем пробуют заполнить поле, которого в записи нет. Подходит то, что прочитает сам формат.
fn guesses() -> [Value; 9] {
    [
        json!(true),
        json!(false),
        json!(1),
        json!(0.5),
        json!(-6.0),
        json!(40.0),
        json!("1"),
        json!("other"),
        json!([]),
    ]
}

/// Документ и всё, чем он мог бы отличаться.
pub struct Variations {
    /// Документ, каким его прочтут из файла.
    pub original: Variation,
    /// Те, которые отличаются от него одним полем и читаются.
    pub others: Vec<Variation>,
    /// Чего в документе нет и чего не выдумать: `tracks/clips/masks`. Таких перемен среди `others` не будет, сколько ни ищи.
    pub absent: BTreeSet<String>,
}

/// Ошибка — документ, который не записать или не прочесть.
pub fn variations(document: &Project) -> Result<Variations, String> {
    let record = encoded(document)?;
    let before = read(&record)?;
    let paths = before.media_sources().iter();
    let paths = paths.filter_map(|own| Some((own.id(), own.asset_path()?.to_owned())));
    let original = Variation {
        field: String::new(),
        record: record.clone(),
        former: Arc::new(paths.collect()),
    };
    let mut found = Vec::new();
    // Ответ — вышел ли из этого другой документ, а если его не прочесть, то почему.
    let mut try_out = |place: &str, value: Value| -> Result<bool, String> {
        let mut changed = record.clone();
        if put(&mut changed, place, value.clone()).is_none() {
            return Ok(false);
        }
        match read(&changed) {
            Ok(document) => {
                let is_other = document != before;
                if is_other {
                    found.push(Variation {
                        field: format!("{place} = {value}"),
                        record: changed,
                        former: Arc::clone(&original.former),
                    });
                }
                Ok(is_other)
            }
            Err(why) => Err(why),
        }
    };
    let mut absent = BTreeSet::new();
    let mut present = BTreeSet::new();
    for place in places_of(&record) {
        let value = record.pointer(&place);
        let is_empty = value.is_none_or(|value| match value {
            Value::Null => true,
            Value::Array(items) => items.is_empty(),
            Value::Object(fields) => fields.is_empty(),
            _ => false,
        });
        let mut can_change = false;
        let guesses = match record.pointer(&place) {
            Some(value) => others(value),
            None => guesses().to_vec(),
        };
        for guess in guesses {
            // Не подошло слово — формат сам назвал те, которые подошли бы.
            let names = match try_out(&place, guess) {
                Ok(is_other) => {
                    can_change |= is_other;
                    continue;
                }
                Err(why) => names_in(&why),
            };
            for name in names {
                can_change |= try_out(&place, json!(name)).unwrap_or(false);
            }
        }
        let kind = kind_of(&place);
        if is_empty && !can_change {
            absent.insert(kind);
        } else {
            present.insert(kind);
        }
    }
    Ok(Variations {
        original,
        others: found,
        // Нет у одного клипа, но есть у другого — значит, есть.
        absent: &absent - &present,
    })
}

/// Запись документа, какой она ляжет в файл.
fn encoded(document: &Project) -> Result<Value, String> {
    let record = encode(ProjectRecord::excerpt(document));
    let record = record.map_err(|error| format!("{error:?}"))?;
    serde_json::from_slice(&record).map_err(|error| error.to_string())
}

/// Тот же документ, а его файлы лежат в других местах: слева прежний путь, справа новый. Так проверка меняет и убирает файлы, не трогая общих.
pub fn relocated(document: &Project, moved: &BTreeMap<String, String>) -> Result<Project, String> {
    let mut record = encoded(document)?;
    relocate(&mut record, moved);
    read(&record)
}

/// То же в любой записи: во входе просьбы пути лежат так же, строками.
pub fn relocate(record: &mut Value, moved: &BTreeMap<String, String>) {
    match record {
        Value::String(text) => {
            if let Some(there) = moved.get(text) {
                text.clone_from(there);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| relocate(item, moved)),
        Value::Object(fields) => fields.values_mut().for_each(|item| relocate(item, moved)),
        _ => {}
    }
}

/// Имя поля без номеров: `/project/tracks/0/clips/2/masks` — это `tracks/clips/masks`.
fn kind_of(place: &str) -> String {
    let parts = place.split('/').skip(2);
    let named = parts.filter(|part| part.parse::<usize>().is_err());
    named.collect::<Vec<_>>().join("/")
}

/// Источник с другим файлом получил бы от правки новую ревизию, а чтение раздаёт их заново и одинаково. Ею службы и узнают, что файл другой.
fn renew_bindings(document: &mut Project, former: &BTreeMap<MediaId, String>) {
    let sources = document.media_sources().iter();
    let paths = sources.filter_map(|source| {
        let former = former.get(&source.id())?;
        let path = source.asset_path().filter(|path| path != former)?;
        Some((source.id(), former.clone(), path.to_owned()))
    });
    for (media, former, path) in paths.collect::<Vec<_>>() {
        for path in [former, path] {
            let relinked = document.relink_media_source(media, &path);
            debug_assert!(relinked.is_ok(), "{relinked:?}");
        }
    }
}

fn read(record: &Value) -> Result<Project, String> {
    // Слова отказа нужны целиком: среди них имена, которые подошли бы.
    FileEnvelope::deserialize(record).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec(record).map_err(|error| error.to_string())?;
    decode(&bytes).map_err(|error| format!("{error:?}"))
}

/// Другие значения того же рода.
fn others(value: &Value) -> Vec<Value> {
    match value {
        Value::Bool(is_on) => vec![json!(!is_on)],
        Value::Number(number) => {
            let number = number.as_f64().unwrap_or_default();
            let whole = number.fract() == 0.0;
            let near = [number + 1.0, number - 1.0, number / 2.0, -number];
            // Целое и дробное формат различает.
            let near = near.map(|near| match whole && near.fract() == 0.0 {
                true => json!(near as i64),
                false => json!(near),
            });
            near.to_vec()
        }
        Value::String(text) => {
            let number = text.parse::<i64>().ok();
            let near = number.map(|number| json!((number + 1).to_string()));
            near.into_iter()
                .chain([json!(format!("{text} other"))])
                .collect()
        }
        // У списка меняют число предметов: последнего нет.
        Value::Array(items) if !items.is_empty() => vec![json!(items[..items.len() - 1])],
        Value::Null | Value::Array(_) | Value::Object(_) => Vec::new(),
    }
}

/// Слова, которые формат назвал, отказываясь от незнакомого: «expected one of `voice`, `music`».
fn names_in(why: &str) -> Vec<String> {
    let known = why.split_once("expected").map(|(_, known)| known);
    let quoted = known.into_iter().flat_map(|known| known.split('`'));
    let names = quoted.skip(1).step_by(2);
    names.map(str::to_owned).collect()
}

fn put(record: &mut Value, place: &str, value: Value) -> Option<()> {
    let (owner, name) = place.rsplit_once('/')?;
    match record.pointer_mut(owner)? {
        Value::Object(fields) => {
            fields.insert(name.to_owned(), value);
        }
        Value::Array(items) => *items.get_mut(name.parse::<usize>().ok()?)? = value,
        _ => return None,
    }
    Some(())
}

/// Все поля записи: и те, что в ней есть, и те, что читатель знает, а записи они ни к чему.
fn places_of(record: &Value) -> Vec<String> {
    let known = RefCell::default();
    let spy = Spy {
        value: record,
        place: String::new(),
        known: &known,
    };
    // Запись только что читалась: здесь нужны одни имена.
    let read = FileEnvelope::deserialize(spy);
    debug_assert!(read.is_ok(), "{read:?}");
    let mut places = known.into_inner();
    add_written(record, "", &mut places);
    places.retain(|place| place.starts_with("/project/"));
    places.sort_unstable();
    places.dedup();
    places
}

fn add_written(value: &Value, place: &str, places: &mut Vec<String>) {
    places.push(place.to_owned());
    match value {
        Value::Object(fields) => {
            let inner = fields.iter();
            inner.for_each(|(name, value)| add_written(value, &format!("{place}/{name}"), places));
        }
        Value::Array(items) => {
            let inner = items.iter().enumerate();
            inner.for_each(|(index, value)| {
                add_written(value, &format!("{place}/{index}"), places);
            });
        }
        _ => {}
    }
}

/// Читает запись и запоминает, какие поля у неё спросили.
struct Spy<'a> {
    value: &'a Value,
    place: String,
    known: &'a RefCell<Vec<String>>,
}

impl<'a> Spy<'a> {
    fn inside(&self, name: &str, value: &'a Value) -> Self {
        Self {
            value,
            place: format!("{}/{name}", self.place),
            known: self.known,
        }
    }
}

impl<'de> Deserializer<'de> for Spy<'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.value {
            Value::Object(fields) => visitor.visit_map(Fields {
                left: fields.iter(),
                next: None,
                owner: self,
            }),
            Value::Array(items) => visitor.visit_seq(Items {
                left: items.iter().enumerate(),
                owner: self,
            }),
            scalar => scalar.deserialize_any(visitor),
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        let places = fields.iter().map(|name| format!("{}/{name}", self.place));
        self.known.borrow_mut().extend(places);
        self.deserialize_any(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.value {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        match self.value {
            Value::Object(fields) if fields.len() == 1 => {
                let (name, value) = fields.iter().next().unwrap_or_else(|| unreachable!());
                let inside = self.inside(name, value);
                visitor.visit_enum(Choice { name, inside })
            }
            other => other.deserialize_enum("", &[], visitor),
        }
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf unit unit_struct seq tuple tuple_struct map
        identifier ignored_any
    }
}

struct Fields<'a> {
    left: serde_json::map::Iter<'a>,
    next: Option<(&'a str, &'a Value)>,
    owner: Spy<'a>,
}

impl<'de> MapAccess<'de> for Fields<'de> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        let Some((name, value)) = self.left.next() else {
            return Ok(None);
        };
        self.next = Some((name, value));
        seed.deserialize(Key(name)).map(Some)
    }

    fn next_value_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<S::Value, Error> {
        let (name, value) = self.next.take().unwrap_or(("", &Value::Null));
        seed.deserialize(self.owner.inside(name, value))
    }
}

/// Имя поля. В записи это всегда строка, но бывают списки, где именем служит номер, и тогда просят число.
struct Key<'a>(&'a str);

impl Key<'_> {
    fn number<'de, V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0.parse() {
            Ok(number) => visitor.visit_u64(number),
            Err(_) => visitor.visit_str(self.0),
        }
    }
}

impl<'de> Deserializer<'de> for Key<'_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_str(self.0)
    }

    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.number(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_enum(self.0.into_deserializer())
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u128 f32 f64 char str string bytes byte_buf option unit unit_struct seq tuple tuple_struct map
        struct identifier ignored_any
    }
}

struct Items<'a> {
    left: std::iter::Enumerate<std::slice::Iter<'a, Value>>,
    owner: Spy<'a>,
}

impl<'de> SeqAccess<'de> for Items<'de> {
    type Error = Error;

    fn next_element_seed<S: DeserializeSeed<'de>>(
        &mut self,
        seed: S,
    ) -> Result<Option<S::Value>, Error> {
        let next = self.left.next();
        let next = next.map(|(index, value)| self.owner.inside(&index.to_string(), value));
        next.map(|item| seed.deserialize(item)).transpose()
    }
}

/// Один из видов, у которого есть что-то внутри.
struct Choice<'a> {
    name: &'a str,
    inside: Spy<'a>,
}

impl<'de> EnumAccess<'de> for Choice<'de> {
    type Error = Error;
    type Variant = Spy<'de>;

    fn variant_seed<S: DeserializeSeed<'de>>(self, seed: S) -> Result<(S::Value, Spy<'de>), Error> {
        let name = seed.deserialize(self.name.into_deserializer())?;
        Ok((name, self.inside))
    }
}

impl<'de> VariantAccess<'de> for Spy<'de> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        serde::Deserialize::deserialize(self)
    }

    fn newtype_variant_seed<S: DeserializeSeed<'de>>(self, seed: S) -> Result<S::Value, Error> {
        seed.deserialize(self)
    }

    fn tuple_variant<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_any(visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_struct("", fields, visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        mask::MaskVector,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        physics::{Grip, LinkKind, Physics, PhysicsRole},
        project::{ClipSpec, TrackKind},
        shape::{Shape, ShapeKind},
        time::{Time, TimeRange},
    };

    /// Меняют и то, что записано, и то, чего в файле нет, потому что стоит как обычно. Каждый раз — что-то одно.
    #[test]
    fn a_field_nobody_wrote_is_varied_too() {
        let mut project = Project::new(Default::default());
        project.add_track(TrackKind::Audio, "A1");
        let found = variations(&project).unwrap();
        let (before, found) = (found.original, found.others);
        let fields: Vec<&str> = found.iter().map(|own| own.field.as_str()).collect();
        for expected in [
            "/project/tracks/0/name = \"A1 other\"",
            "/project/tracks/0/locked = true",
            "/project/tracks/0/solo = true",
            "/project/tracks/0/volume_db = -6.0",
            "/project/tracks/0/role = \"music\"",
        ] {
            assert!(fields.contains(&expected), "{expected}: {fields:#?}");
        }
        let before = before.document().unwrap();
        for own in &found {
            assert_ne!(own.document().unwrap(), before, "{}", own.field);
        }
    }

    /// Чего в документе нет, то названо: выдумать маску или эффект перебором нельзя. Появился хоть один — его больше не называют.
    #[test]
    fn what_the_film_lacks_is_named() {
        let mut project = Project::new(Default::default());
        let absent = |project: &Project| variations(project).unwrap().absent;
        assert!(absent(&project).contains("sources"));
        assert!(absent(&project).contains("markers"));
        let streams = MediaStreams::only(MediaKind::Audio);
        let spec = MediaSourceSpec::new("voice", streams, Time::from_ticks(1));
        project.add_source(spec).unwrap();
        let after = absent(&project);
        assert!(!after.contains("sources"), "{after:?}");
        assert!(after.contains("sources/corrections"), "{after:?}");
        assert!(!after.contains("sources/name"), "{after:?}");
    }

    /// Файл у источника другой — и ревизия другая, как после настоящей правки. Остальные поля её не трогают.
    #[test]
    fn a_source_with_another_file_has_another_revision() {
        let mut project = Project::new(Default::default());
        let streams = MediaStreams::only(MediaKind::Audio);
        let spec = MediaSourceSpec::new("voice", streams, Time::from_ticks(1));
        project.add_source(spec.with_path("/voice.wav")).unwrap();
        let found = variations(&project).unwrap();
        let (before, found) = (found.original, found.others);
        let revision = |project: &Project| {
            let source = project.media_sources().first();
            source.map(|source| source.content_key().revision())
        };
        let before = revision(&before.document().unwrap());
        let mut renewed = 0;
        for own in &found {
            let document = own.document().unwrap();
            let Some(source) = document.media_sources().first() else {
                continue;
            };
            let is_same_file = source.asset_path() == Some("/voice.wav");
            let is_same = revision(&document) == before;
            assert_eq!(is_same, is_same_file, "{}", own.field);
            renewed += usize::from(!is_same_file);
        }
        assert!(renewed > 0);
    }

    /// Концы верёвки записаны под номерами. И у того, за что конец держится, меняют каждое поле.
    #[test]
    fn a_field_under_a_number_is_varied_too() {
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Text, "T");
        let second = TimeRange::new(Time::ZERO, Time::from_ticks(1_000)).unwrap();
        let held = ClipSpec::shape(Shape::new(ShapeKind::Star), second);
        let pieces = vec![project.add_clip(track, held).unwrap()];
        let track = project.add_track(TrackKind::Text, "T2");
        let mut rope = Physics::new(PhysicsRole::Link(LinkKind::Rope));
        let spot = MaskVector::new(5.0, 7.0);
        rope.set_grip(1, Some(Grip { pieces, spot }));
        let line = ClipSpec::shape(Shape::new(ShapeKind::Line), second).with_physics(rope);
        project.add_clip(track, line).unwrap();
        let found = variations(&project).unwrap().others;
        let fields = found.iter().filter(|own| own.field.contains("/grips/1/"));
        assert!(fields.count() > 0, "{found:#?}");
    }
}
