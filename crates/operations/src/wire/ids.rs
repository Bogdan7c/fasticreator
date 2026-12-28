//! Имена объектов во входе команд: «clip:12» или то, что создала более ранняя команда пакета.
use super::{Around, Wire};
use crate::{fault::Fault, names::Names, reads::gone, reasons};
use document::model::{
    copies::ZoneNumber,
    creative::EffectStack,
    difference::DocumentObject,
    ids::{
        ClipId, CompoundId, EffectId, FolderId, InstrumentId, MarkerId, MaskId, MediaId, MotionId,
        NoteId, ObjectId, PatternId, TableId, TrackId, TransitionId,
    },
    pins::PinNumber,
    project::{Clip, Track},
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

    /// Есть ли такой объект там, где его ищет команда.
    fn is_there(self, around: &Around<'_>) -> bool;
}

macro_rules! numbered {
    ($($id:ty = $kind:ident, there if $found:expr;)+) => {$(
        impl Numbered for $id {
            const KIND: ObjectKind = ObjectKind::$kind;

            fn is_there(self, around: &Around<'_>) -> bool {
                let found: fn(Self, &Around<'_>) -> bool = $found;
                found(self, around)
            }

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

/// Стопки правок, среди которых ищут эффект или папку: у клипов, дорожек и файлов.
fn stacks<'a>(around: &Around<'a>) -> impl Iterator<Item = &'a EffectStack> {
    let clips = around.clips().map(Clip::effects);
    let tracks = around.project.tracks().iter().map(Track::effects);
    let files = around.project.media_sources().iter();
    clips
        .chain(tracks)
        .chain(files.map(|file| file.corrections()))
}

numbered! {
    MediaId = Media, there if |id, around| around.project.media_source(id).is_some();
    TrackId = Track, there if |id, around| around.project.track(id).is_some();
    ClipId = Clip, there if |id, around| around.clip(id).is_some();
    EffectId = Effect, there if |id, around| stacks(around).any(|stack| stack.instance(id).is_some());
    FolderId = EffectFolder, there if |id, around| {
        stacks(around).any(|stack| stack.folders().iter().any(|folder| folder.id == id))
    };
    MaskId = Mask, there if |id, around| around.clips().any(|clip| clip.mask(id).is_some());
    MotionId = Motion, there if |id, around| {
        let has = |clip: &Clip| clip.motions().as_slice().iter().any(|motion| motion.id() == id);
        around.clips().any(has)
    };
    TransitionId = Transition, there if |id, around| {
        around.project.transitions().iter().any(|transition| transition.id() == id)
    };
    MarkerId = Marker, there if |id, around| {
        around.project.markers().iter().any(|marker| marker.id() == id)
    };
    CompoundId = Compound, there if |id, around| around.project.compound(id).is_some();
    TableId = Table, there if |id, around| around.project.tables().get(id).is_some();
    ObjectId = TrackedObject, there if |id, around| {
        around.project.tracked_objects().get(id).is_some()
    };
    InstrumentId = Instrument, there if |id, around| {
        around.project.instruments().get(id).is_some()
    };
    PatternId = Pattern, there if |id, around| around.project.patterns().get(id).is_some();
    NoteId = Note, there if |id, around| around.project.pattern_of_note(id).is_some();
}

macro_rules! numbered_in_clip {
    ($($number:ty = $kind:ident { $field:ident }, there if $found:expr;)+) => {$(
        /// Номер внутри клипа вместе с самим клипом.
        impl Numbered for (ClipId, $number) {
            const KIND: ObjectKind = ObjectKind::$kind;

            fn is_there(self, around: &Around<'_>) -> bool {
                let (clip, number) = self;
                let found: fn(&Clip, $number) -> bool = $found;
                around.clip(clip).is_some_and(|clip| found(clip, number))
            }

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
    PinNumber = Pin { pin }, there if |clip, pin| {
        clip.pins().is_some_and(|own| own.numbers().any(|known| known == pin))
    };
    ZoneNumber = Zone { zone }, there if |clip, zone| {
        clip.copies().is_some_and(|own| own.zones().any(|known| known == zone))
    };
    ForceNumber = Force { force }, there if |clip, force| {
        clip.simulation().is_some_and(|own| own.forces().any(|known| known == force))
    };
}

/// Вид графики зовётся вместе с графикой.
impl Numbered for (CompoundId, Id) {
    const KIND: ObjectKind = ObjectKind::Look;

    fn is_there(self, around: &Around<'_>) -> bool {
        let (compound, look) = self;
        let compound = around.project.compound(compound);
        compound.is_some_and(|own| own.looks().iter().any(|known| known.id() == look))
    }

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

    fn is_there(self, around: &Around<'_>) -> bool {
        let mut formats = around.project.formats().iter();
        formats.any(|format| format.id() == self.0)
    }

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

/// Объект документа под этим именем. Папки, движения, связи и общие правки — части клипов: о них по отдельности не спорят.
pub(crate) fn document_object(name: &Name, around: &Around<'_>) -> Result<DocumentObject, Fault> {
    object_under(name, Some(around))
}

/// То же, когда места не назвали: есть ли такой объект и где он лежит, скажет тот, кому имя передадут.
pub fn object_of(name: &Name) -> Result<DocumentObject, Fault> {
    object_under(name, None)
}

/// `around` — где объект обязан быть. `None` — не проверять.
fn object_under(name: &Name, around: Option<&Around<'_>>) -> Result<DocumentObject, Fault> {
    fn there<T: Numbered>(name: &Name, around: Option<&Around<'_>>) -> Result<T, Fault> {
        let is_here = |own: &T| around.is_none_or(|around| own.is_there(around));
        T::of_name(name).filter(is_here).ok_or_else(|| gone(name))
    }
    use DocumentObject as Object;
    Ok(match name.kind() {
        ObjectKind::Project => Object::Project,
        ObjectKind::Media => Object::Media(there(name, around)?),
        ObjectKind::TrackedObject => Object::Tracked(there(name, around)?),
        ObjectKind::Table => Object::Table(there(name, around)?),
        ObjectKind::Compound => Object::Compound(there(name, around)?),
        ObjectKind::Look => {
            let (compound, look) = there(name, around)?;
            Object::Look { compound, look }
        }
        ObjectKind::Format => {
            let Format(format) = there(name, around)?;
            Object::Format(format)
        }
        ObjectKind::Track => Object::Track(there(name, around)?),
        ObjectKind::Clip => Object::Clip(there(name, around)?),
        ObjectKind::Effect => Object::Effect(there(name, around)?),
        ObjectKind::Mask => Object::Mask(there(name, around)?),
        ObjectKind::Pin => {
            let (clip, pin) = there(name, around)?;
            Object::Pin { clip, pin }
        }
        ObjectKind::Zone => {
            let (clip, zone) = there(name, around)?;
            Object::Zone { clip, zone }
        }
        ObjectKind::Force => {
            let (clip, force) = there(name, around)?;
            Object::Force { clip, force }
        }
        ObjectKind::Transition => Object::Transition(there(name, around)?),
        ObjectKind::Marker => Object::Marker(there(name, around)?),
        ObjectKind::Instrument => Object::Instrument(there(name, around)?),
        ObjectKind::Pattern => Object::Pattern(there(name, around)?),
        ObjectKind::Note => Object::Note(there(name, around)?),
        _ => return Err(Fault::new(reasons::OBJECT_WRONG_KIND).about(name.clone())),
    })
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

    /// Объекта, которого нет, здесь не бывает ни в одном поле. Документ такое местами молча пропускает: из окна чужой
    /// номер прийти не может. А клиенту со стороны молчание — ложное «готово».
    fn read(self, around: &Around<'_>) -> Result<T, Fault> {
        let name = named(&self.text, T::KIND, around.names)?;
        match T::of_name(&name) {
            Some(own) if own.is_there(around) => Ok(own),
            Some(_) => Err(gone(&name)),
            None => Err(Fault::new(reasons::OBJECT_WRONG_KIND).about(name)),
        }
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
            WHICH: {"type": "integer", "minimum": 0, "default": 0},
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
pub type InstrumentRef = Ref<InstrumentId>;
pub type PatternRef = Ref<PatternId>;
pub type NoteRef = Ref<NoteId>;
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
