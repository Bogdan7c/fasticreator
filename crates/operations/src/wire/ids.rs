//! Имена объектов во входе команд: «clip:12» или то, что создала более ранняя команда пакета.
use super::{Around, Wire};
use crate::{fault::Fault, names::Names, reasons};
use document::model::{
    copies::ZoneNumber,
    ids::{
        ClipId, CompoundId, EffectId, FolderId, MarkerId, MaskId, MediaId, MotionId, ObjectId,
        TableId, TrackId, TransitionId,
    },
    pins::PinNumber,
    simulation::ForceNumber,
};
use property::Id;
use protocol::{ObjectId as Name, ObjectKind};
use schemars::{JsonSchema, Schema, SchemaGenerator, generate::Contract, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{borrow::Cow, marker::PhantomData};

/// Номер документа, у которого есть вид.
pub trait Numbered: Copy {
    const KIND: ObjectKind;

    /// `None` — имя другого вида.
    fn of_name(name: &Name) -> Option<Self>;

    fn name(self) -> String;
}

macro_rules! numbered {
    ($($id:ty = $kind:ident),+ $(,)?) => {$(
        impl Numbered for $id {
            const KIND: ObjectKind = ObjectKind::$kind;

            fn of_name(name: &Name) -> Option<Self> {
                match name {
                    Name::$kind(number) => Some(Self::from_value(*number)),
                    _ => None,
                }
            }

            fn name(self) -> String {
                Name::$kind(self.value()).to_string()
            }
        }
    )+};
}

numbered! {
    MediaId = Media,
    TrackId = Track,
    ClipId = Clip,
    EffectId = Effect,
    FolderId = EffectFolder,
    MaskId = Mask,
    MotionId = Motion,
    TransitionId = Transition,
    MarkerId = Marker,
    CompoundId = Compound,
    TableId = Table,
    ObjectId = TrackedObject,
}

macro_rules! numbered_in_clip {
    ($($number:ty = $kind:ident { $field:ident }),+ $(,)?) => {$(
        /// Номер внутри клипа вместе с самим клипом.
        impl Numbered for (ClipId, $number) {
            const KIND: ObjectKind = ObjectKind::$kind;

            fn of_name(name: &Name) -> Option<Self> {
                match name {
                    Name::$kind { clip, $field } => {
                        Some((ClipId::from_value(*clip), <$number>::new(*$field)?))
                    }
                    _ => None,
                }
            }

            fn name(self) -> String {
                let (clip, number) = self;
                Name::$kind { clip: clip.value(), $field: number.value() }.to_string()
            }
        }
    )+};
}

numbered_in_clip! {
    PinNumber = Pin { pin },
    ZoneNumber = Zone { zone },
    ForceNumber = Force { force },
}

/// Вид графики зовётся вместе с графикой.
impl Numbered for (CompoundId, Id) {
    const KIND: ObjectKind = ObjectKind::Look;

    fn of_name(name: &Name) -> Option<Self> {
        match name {
            Name::Look { compound, look } => {
                Some((CompoundId::from_value(*compound), Id::new(look.as_str())?))
            }
            _ => None,
        }
    }

    fn name(self) -> String {
        let (compound, look) = self;
        format!(
            "{}:{}/{}",
            Self::KIND.word(),
            compound.value(),
            look.as_str()
        )
    }
}

/// Постоянное имя формата кадра. Обычные имена читает [`Key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format(Id);

impl Numbered for Format {
    const KIND: ObjectKind = ObjectKind::Format;

    fn of_name(name: &Name) -> Option<Self> {
        match name {
            Name::Format(format) => Id::new(format.as_str()).map(Self),
            _ => None,
        }
    }

    fn name(self) -> String {
        format!("{}:{}", Self::KIND.word(), self.0.as_str())
    }
}

/// Слово, под которым пакет помнит созданное.
const CREATED: &str = "$created";
/// Которое из созданных одного вида, с нуля.
const WHICH: &str = "which";

/// Ссылка на объект вида `T`: его имя или созданное раньше в том же пакете.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Ref<T> {
    text: Value,
    #[serde(skip)]
    kind: PhantomData<T>,
}

impl<T> Ref<T> {
    fn of(text: String) -> Self {
        Self {
            text: Value::String(text),
            kind: PhantomData,
        }
    }
}

/// Имя объекта из строки или из памяти пакета.
fn named(value: &Value, wanted: ObjectKind, names: &Names) -> Result<Name, Fault> {
    let expected = |fault: Fault| fault.with("expected", wanted.word());
    match value {
        Value::String(text) => {
            let name: Name = text
                .parse()
                .map_err(|_| expected(Fault::new(reasons::OBJECT_UNREADABLE)))?;
            if name.kind() == wanted {
                Ok(name)
            } else {
                let got = name.kind().word();
                let fault = Fault::new(reasons::OBJECT_WRONG_KIND).with("got", got);
                Err(expected(fault).about(name))
            }
        }
        Value::Object(table) => {
            let created = table.get(CREATED).and_then(Value::as_str);
            let which = table.get(WHICH).map(Value::as_u64);
            let known = usize::from(created.is_some()) + usize::from(which.is_some());
            match (created, which) {
                (Some(label), None) if known == table.len() => names.find(label, wanted, None),
                (Some(label), Some(Some(which))) if known == table.len() => {
                    // Больше `usize` созданных объектов не бывает: такого по счёту просто нет.
                    let which = usize::try_from(which).unwrap_or(usize::MAX);
                    names.find(label, wanted, Some(which))
                }
                _ => Err(expected(Fault::new(reasons::OBJECT_UNREADABLE))),
            }
        }
        other => Err(Fault::wrong_type(wanted.word(), other)),
    }
}

impl<T: Numbered> Wire for Ref<T> {
    type Model = T;

    fn read(self, around: &Around<'_>) -> Result<T, Fault> {
        let name = named(&self.text, T::KIND, around.names)?;
        T::of_name(&name).ok_or_else(|| Fault::new(reasons::OBJECT_WRONG_KIND).about(name))
    }

    fn write(model: &T) -> Self {
        Self::of(model.name())
    }
}

/// Схема ссылки на объект. В ответах созданного по имени не бывает: там всегда готовый номер.
fn reference(kind: ObjectKind, generator: &SchemaGenerator) -> Schema {
    let own = json_schema!({"type": "string", "pattern": kind.pattern(), "x-object": kind.word()});
    if *generator.contract() == Contract::Serialize {
        return own;
    }
    json_schema!({
        "x-object": kind.word(),
        "oneOf": [own, created_schema()],
    })
}

fn created_schema() -> Schema {
    json_schema!({
        "type": "object",
        "properties": {
            CREATED: {"type": "string"},
            WHICH: {"type": "integer", "minimum": 0},
        },
        "required": [CREATED],
        "additionalProperties": false,
    })
}

impl<T: Numbered> JsonSchema for Ref<T> {
    fn schema_name() -> Cow<'static, str> {
        let words = T::KIND.word().split('_').map(|word| {
            let (first, rest) = word.split_at(1);
            first.to_uppercase() + rest
        });
        format!("{}Ref", words.collect::<String>()).into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        reference(T::KIND, generator)
    }
}

pub type ClipRef = Ref<ClipId>;
pub type TrackRef = Ref<TrackId>;
pub type MediaRef = Ref<MediaId>;
pub type EffectRef = Ref<EffectId>;
pub type FolderRef = Ref<FolderId>;
pub type MaskRef = Ref<MaskId>;
pub type MotionRef = Ref<MotionId>;
pub type TransitionRef = Ref<TransitionId>;
pub type MarkerRef = Ref<MarkerId>;
pub type CompoundRef = Ref<CompoundId>;
pub type TableRef = Ref<TableId>;
pub type ObjectRef = Ref<ObjectId>;
pub type PinRef = Ref<(ClipId, PinNumber)>;
pub type ZoneRef = Ref<(ClipId, ZoneNumber)>;
pub type ForceRef = Ref<(ClipId, ForceNumber)>;
pub type LookRef = Ref<(CompoundId, Id)>;

/// Ссылка на формат кадра: «format:format-1».
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(inline)]
pub struct FormatRef(Ref<Format>);

impl Wire for FormatRef {
    type Model = Id;

    fn read(self, around: &Around<'_>) -> Result<Id, Fault> {
        self.0.read(around).map(|Format(id)| id)
    }

    fn write(model: &Id) -> Self {
        Self(Ref::write(&Format(*model)))
    }
}

/// Постоянное имя: ручки, варианта списка, вида или формата.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Key(pub String);

impl Key {
    pub(crate) fn id(&self) -> Option<Id> {
        Id::new(&self.0)
    }
}

impl Wire for Key {
    type Model = Id;

    fn read(self, _: &Around<'_>) -> Result<Id, Fault> {
        self.id().ok_or_else(|| Fault::unreadable("key"))
    }

    fn write(model: &Id) -> Self {
        Self(model.as_str().to_owned())
    }
}

/// Как выглядит постоянное имя.
pub(crate) const KEY_PATTERN: &str = "^[a-z][a-z0-9_-]*$";

impl JsonSchema for Key {
    fn schema_name() -> Cow<'static, str> {
        "Key".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Постоянное имя ручки, варианта списка, вида или формата.",
            "type": "string", "pattern": KEY_PATTERN, "maxLength": Id::MAX_LENGTH,
        })
    }
}
